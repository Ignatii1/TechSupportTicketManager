# The Rust app: where things are

Commands and the list of files with their checks — `rust/README.md`. The C# app is the oracle of what the two share: a port keeps its behaviour rule by rule. This file: the shape of the code, what holds everywhere, gotchas.
The rules of an area — in its own file; find the section by the version or the layer (`grep -n '^## ' docs/map/rust-*.md`):

| File | Sections |
|---|---|
| `rust-core.md` | the layers ported from C#: data files, settings, start-up, tray, client, what `State` and messages do |
| `rust-board.md` | the board (1.3.0), auto-sync (layer 5), the personal mode (1.7.0), silent tickets and new versions (1.11.0), whose turn (1.13.0, 1.17.0) |
| `rust-card.md` | similar tickets (1.6.0), the agent's texts (1.9.0), «Ответить…» (1.14.0, 1.18.0), files and letters (1.15.0), marking (1.16.0) |
| `rust-search.md` | the search window (1.2.0, layers 3.2, 3.3, 0.14.0), `Ctrl+K` (1.4.0, 1.8.0) |
| `rust-base.md` | the knowledge base: open tickets and git (1.1.0), its window (1.5.0), `OPEN.md` (1.10.0), pictures (1.12.0), the export (layers 4.1–4.5) |

## The shape of the code (1.20.0)

**Rules live without the window** (`src/*.rs`, `src/export/`, `src/intraservice/`, `src/autosync/`, `src/settings/`): plain functions and values, checked without a window; `tests/architecture.rs` refuses `slint` there.

**The window** — `src/app.rs` and `src/app/`:
- `app.rs`: `App`, `State` (36 fields: a field per section, not per fact), opening, edits (`edit`, `changed_all`), drawing the board (`refresh_in`), saving. A new fact goes into the state of its section, not into `State`.
- `wire.rs`: which callback of the board's window does what, by subject; a section's own window is wired in its file (`wire_…`). `links.rs`: `Links` — what a callback needs (windows as weak references, state, queues, timers): `l.on(w, |w, l| …)`, with an argument — `l.with(…)`.
- `messages.rs`: `Message` — what threads send to the board — and `receive`, dispatch only. `work.rs`: the only place that starts a thread (§ 1.19.0).
- `outside.rs`: everything called outside the program (clipboard, shell, DPAPI, tray, folder picker) and the seams of the checks (`use_…`). `exports.rs`: the automatic export. `header.rs`: what the program says of itself. `rows.rs`: the rows the windows draw, `put` (update in place), `card_data`. `adding.rs`: quick capture.
- sections: `panel.rs`, `attachments.rs`, `attach_note.rs`, `conversations.rs`, `similar.rs`, `pages.rs`, `queries.rs`, `marking.rs`, `reply.rs` (`reply/form.rs` — the forms' state, `reply/look.rs` — reading the ticket), `autosync.rs`, `refresh.rs`, `silence.rs`, `turns.rs`, `update.rs`, `centre.rs`, `settings.rs`, `apply.rs`, `dialog.rs`,
  `palette.rs` (`palette/list.rs` — what is in the list and what is chosen, `palette/base.rs` — the base), `finder.rs` (`finder/form.rs` conditions ↔ fields, `selection.rs` ticks, `texts.rs` texts and copying, `exports.rs`, `preview.rs`, `answered.rs` — `Finder::awaits`: the one place that decides whether an answer is still wanted, `line.rs`, `base.rs`, `wire.rs`).

**The markup** — `ui/`: `board.slint` (the window and its keys; exports everything), `bars.slint` (toolbar, notices), `card.slint` (card, column), `panel.slint` and `panel-parts.slint`, `overlays.slint` (question, empty board, drop hint), `tray.slint`, `capture.slint`, `settings.slint`, `search.slint` with `search-{parts,preview,form,bars}.slint`, `centre.slint`, `palette.slint`, `reply.slint`, `common.slint`.
A check that reads markup as text reads all of it: `common::markup()`, `common::component("Panel")`.

**The export** — `src/export/run.rs` (the engine) with `run/ticket.rs` (one ticket), `run/found.rs` (`Pages`, `Walk`: the two passes over a list), `run/turn.rs` (the queue and the gate), `run/words.rs`; `files.rs` with `files/{names,index}.rs`. The client — `src/intraservice/mod.rs` (requests), `types.rs`, `body.rs`, `files.rs`, `write.rs` (the only write).

**The size of the exe** is held by CI (25 MB, `rust.yml`): own code is built for size (`opt-level = "z"`, `rust/Cargo.toml`), the libraries for speed. Measure it on MSVC (a dispatched run without `release_tag` builds and says the size): the gnu target answers something else.

**Moving code**: `cargo check` names every place of a renamed field (that is how `State` was regrouped); pictures of all windows before and after a change of markup must be the same bytes: `faketime -f '2027-03-17 12:00:00' target/debug/examples/shot <folder>` twice and `diff -rq` (only `settings-full.png` differs: it shows memory).

## 1.19.0: a crash is an answer, one clock, the shape of the code (`src/crash.rs`, `src/app/work.rs`, `src/clock.rs`, `tests/architecture.rs`)

- **A crash in the background** (`app/work.rs`): the release unwinds. Every thread of the window starts through `work(job, body, fell)`: the body sends its answers as always, a panic calls `fell(CRASHED)`, which sends the answer that ends the job — the section's words of a failed request with «сбой программы — подробности в errors.log» in place of the reason.
  An answer of `fell` must be harmless when the job has already ended: the window checks it against the state of the section (generation, stage, «busy»). A new job: a variant of `Job` with a name, a scenario in the file `suite_of` names (`tests/common/work_kit.rs`, no `_` there — it won't compile without one).
  **Sending a reply is the exception by meaning**: a crash of `ReplySend` is an unknown outcome — said, the ticket is read again, never repeated, never «не отправлено».
- **The panic hook** (`crash::install`): the window's thread — journal, box, `abort` (its state may be half changed); any other thread — one line «Сбой в фоне (<работа>): файл:строка: слова». `crash::words` keeps the first line up to the first quote: Rust quotes the data there (ticket text, server text).
- **One clock** (`src/clock.rs`): `now()` for days, `instant()` for pauses and ages. A check moves it (`set`, `advance`), the program never. Window checks stand on one day (`common/window.rs::stand_on_day`, 2027-03-17), `TB_DAY=2028-02-29 cargo test …` puts them on another; the gate repeats those that draw days on three more.
  A file the program compares by its time gets that time from the kit (`write_that_day`). `std::time::Instant` left: only where a check measures itself.
- **The shape of the code** (`tests/architecture.rs`): what may use the window, the clock, threads; sizes of functions (100 lines) and files (1000), for everybody since 1.20.0; the number of fields of `State` (36); dropped errors explained; the release's text for the version. Red → split the thing or move it, don't raise the number.
- **Lints**: `#![warn(…)]` at the top of `src/lib.rs` and `src/main.rs` (the gate runs clippy with `-D warnings`), not in `Cargo.toml`: there they would also hold for the checks, where `unwrap` is the check.
- **Random broken data** (`tests/broken_input.rs`): 26 groups of parsers, 8 seconds, the same data every time; `BROKEN_SECS=600 BROKEN_SEED=7` — a longer look elsewhere.
- **CI** (`rust.yml`): `deps` (`cargo deny`, also weekly), two halves of the checks (`tools/shard.py`), the exe — at the same time; only the job `release` may write. A new advisory turns `deps` red without a change of ours: update the package, or accept it in `rust/deny.toml` with a reason.

## 1.23.0: the program reports about itself (`src/diagnostics.rs`, `src/diagnostics/report.rs`, `src/app/diagnosis.rs`, `src/session.rs`)

- **Counted where everything passes**, so a new feature is counted by itself: every background job — in `app/work.rs` (its body returns `Done`: it won't compile without saying whether it went well; 403 and 404 are answers about a ticket, not
  failures — `about_the_ticket`), every line of `errors.log` — in `journal::append`, every request to Intraservice — in `Client::get_within`, the parts of a pass — `part_done` in `autoexport.rs` (a stopped one says nothing), the hot key — `main.rs`.
  Marked by hand is only what the user presses: `diagnostics::used(Use::…)`. **A new button worth knowing about → a new `Use`** (name + `ALL`; the name is the key in the file: don't rename).
- One count per process (`KEEPER`, a static behind a lock). Until `start(dir)` it counts and writes nothing — so a read-only board and the checks leave no file. `diagnostics.json`: once a minute, after the report, on exit; the lock is not held while
  writing, nothing is retried (the window's thread calls it). The panic hook uses `fell` (`try_lock`): the lock may be held by the very code that fell. Broken or unreadable — set aside as `.corrupt`, begun anew.
- **Words of errors: a whitelist** (`diagnostics/words.rs`). Hiding what is foreign was tried first and leaked in six places (titles in file names, attachments, the server's answer, GitHub logins, hosts). Now only the phrases in `PHRASES` and codes (`HTTP 500`, `os error 5`,
  `#702180`, `src/….rs:12`) get through, the rest is «…». **A new line of the journal → its beginning into `PHRASES`** (a check reads `src` and is red without it). Column titles are the user's words: the report names the usual ones.
- **A torn run** = `running` was still set at the next start. A shutdown of Windows is not one: `session.rs` holds an invisible top-level window for `WM_ENDSESSION` (a message-only window, the tray's, doesn't get it).
- **A stall** = `WM_TIMER` of that window came late by 2–120 s; more — the PC slept. Not a Slint timer: those stand still while the tray's menu, «Сохранить как» or a drag of the title bar runs its own message loop, and every opened menu would be a stall.
- **The report** `TICKETBOARD.md` in the root of the base: written by the pass before the push, also when Intraservice is down; only when `report_due`: a day has passed, or `print` (the version and the names of the troubles, no numbers) has changed —
  each rewriting is a commit. «Не выходит» goes away when nobody has tried for a week. Headings and order are fixed; a change of them → `FORM` + 1 (the agent of the base reads it).
- `errors.log` over 1 MB becomes `errors.old.log` at start (`journal::rotate`).
- Checks: `tests/diagnostics.rs` (the rules and the text), `tests/diagnostics_app.rs` (the window and the pass; one test, sections in order: the count is one per process), `tests/crash.rs`, `tests/session.rs` (Windows CI).

## Notes and gotchas

- **A read-only text can go away with the focus** (1.8.1, `Reading` in `ui/board.slint`): Slint destroys the element and tells nobody, and then no one hears the keys.
  `Reading.last` — the last focus was taken by a `Selectable`, not by a field one types in; whoever removes such texts (both ⟳ of the panel, a change of the
  card in `select_key`) gives the focus to the board only then. A new field in the board window that takes typing must set it to `false`.
- **`reveal`** scrolls a column to the selected card only once the card fits in it: a minimized window is 0×0.

- **Keys under the Russian layout** (0.9.1, `src/keys.rs`, `tests/keys.rs`): Slint matches Ctrl+V/C/X/A/Z/Y by the key's
  text (`InternalKeyEvent::shortcut`: `"v"`), and the V key gives «м» under the Russian layout. Each window's root
  FocusScope (`capture-key-pressed`, before any field) sends Ctrl+«м/с/ч/ф/я/н» to `latin-key`, which dispatches the same
  key in Latin. A field outside that FocusScope (a popup window) gets none of it. The board's own keys already take both
  letters (`n`/`т`, `/`/`.`).
- **Repaint in place** (`tests/repaint.rs`): on Windows the software renderer draws only what changed into the reused
  buffer (age 1) or one of two swapped ones (age 2). The check runs three identical apps — from scratch, in place, two
  buffers — and compares pixels after each pick at 100/125/150 %. Choose the buffer type per frame by the buffer's age, as
  `i-slint-backend-winit` does: `set_repaint_buffer_type` clears the renderer's cache, so switching it to get a reference
  makes the next frame a full one and hides the bug.
  Why lines vanish at 125 % (1.2.0): Slint widens the changed area to whole pixels and clears it, but draws only the items the
  *unwidened* area touches — a neighbour less than a pixel away is wiped. So the list's rows start on whole pixels (the wrapper
  in `ui/search.slint`, a row height that is a multiple of 4) and the line above the list keeps 1 px off it. The mouse moving over
  the rows shows it every time; clicks only sometimes. Not covered for the search window: a custom scale such as 110 %.
  A rounded corner cut by the edge of the redrawn area is smoothed a little differently: up to 10 steps of 255 on 4 pixels (45 dates of a year, three scales) — not a bug; the kit counts from 14, a wiped line gives hundreds of pixels.
  The days of «Вернуться…» are named by today's date, so their places move with it: this check was green on 29 December and red on the 30th. `faketime '<date>' <test binary>` runs a check on another day.
  The board (1.3.0): the toolbar's height is rounded up to a whole pixel, a line under anything that scrolls or repaints keeps 1 px off.
- **The folder field** (`files::bad_folder_part`): a part ending in a space or a dot is refused by name — Windows trims
  them only from the last part of a path, so `create_dir_all` makes «папка» and then can't find «папка \внутри»
  (os error 3; `tests/export_rows.rs`, Windows only).

- **Rust mutants** (`cargo-mutants`, copy mode): `-C=--test -C=<name>` (or `-C=--lib`) per check — without it every
  mutant builds all the test targets and the example; `--iterate` reruns only the survivors; `--cargo-test-arg` limits
  the run, not the build. Since the refactor round (2026-12-05) runs are incremental: each copy builds its dependencies
  once at `opt-level = 1` (5–8 min under load), then a mutant rebuilds in ~10 s — short runs (a few mutants) got slower,
  long ones faster. Don't edit `rust/` while a run is going: each run copies the tree at its start, and a version bump
  mid-run made 60 of 62 mutants «unviable». `debug = 0` and the dependencies' opt-level live in `rust/Cargo.toml`; a
  per-call override builds a second set of everything (it grew `rust/target` to 21 GB, later 42 GB, and a mutant run
  died of «No space left on device»). **`--warm`** (1.2.0) skips those 5 minutes per file: `tools/mutants.py` makes `-j`
  copies of `rust/` with the built `target` itself, keeping the files' times (cargo-mutants' own `--copy-target` loses
  them, so cargo rebuilds everything), and runs a shard in place in each: `finder/base.rs` 16 min → 3. Build the checks
  first (`cargo test --no-run`), have `-j` × the size of `target` free, no `--iterate` with it. The window tests set `App::use_export_options` (no 3 s «files still there?» wait).
