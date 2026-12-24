# PLAN.md — 1.11.0 and 1.12.0: silent tickets, a notice about a new version, text on screenshots

Agreed with the user on 2026-12-24. This file is the source of the task cards: the lead copies a card as it stands into the worker's prompt. Order, reasons and
results go to `docs/HISTORY.md` as always; when a release is out, its part here is deleted.

| Release | What the user gets | Cards |
|---|---|---|
| **1.11.0** | Tickets where nobody has answered us for days are seen on the board and in `OPEN.md`; the program says when a new version is out | L0, S1, S2, S3, U1, U2 |
| **1.12.0** | The words on screenshots are found by `Ctrl+K` and by the agent | L1, O1, O2, O3, O4, O5 |

## Who does what

The lead is the session itself. **There are no reviewer agents in this plan: the lead reviews every card** (the user's decision). In return the difficult cards get the stronger model for
both the checks and the code, because nobody else reads them before the lead does.

| Card | What | Checks (tester) | Code (builder) | Why this model |
|---|---|---|---|---|
| L0 | Settings fields, stubs, signatures for 1.11.0 | lead | lead | Several cards need the same lines of `settings/mod.rs`: written once, nobody collides |
| S1 | The rule «silent for N days», the setting, a line in `OPEN.md` | sonnet | sonnet | A pure rule with exact examples |
| S2 | From the pass to the board: whose word, kept fresh | **opus** | **opus** | Threads, late answers, midnight, cards that moved meanwhile: this is where past rounds had their bugs |
| S3 | The mark on a card and the button «Молчат · N» | sonnet | sonnet | Markup after an existing pattern; the lead judges the picture |
| U1 | Ask GitHub for the latest release | **opus** | sonnet | The first request to a host other than Intraservice: the checks fix what may be sent and opened, the code is short |
| U2 | The notice, the switch, «skip this version» | sonnet | sonnet | A strip and two settings after existing patterns |
| L1 | Settings field, stubs, signatures for 1.12.0 | lead | lead | As L0 |
| O1 | Reading one picture with Windows | **opus** | **opus** | System interfaces, threads, memory; can be run only on Windows |
| O2 | The file with a ticket's texts: writing and reading it back | **opus** | sonnet | The format is read by the agent and stays for years: the checks are the hard part |
| O3 | The queue in the background: what to read, how much per pass, stop and resume | **opus** | **opus** | State, disk, sharing the base with the export |
| O4 | `Ctrl+K` finds those words; the preview shows them | sonnet | sonnet | One more source for the existing index |
| O5 | Progress and the switch in the window «База знаний» | sonnet | sonnet | After an existing pattern |

- The role files say `sonnet` for both roles; for an opus card the lead passes `model: "opus"` when it starts the worker.
- **A sonnet card returned twice goes to opus**, an opus card returned twice is the lead's: the same brief a third time won't give another answer.

## How a card runs

1. The lead writes the round's check list into `docs/HISTORY.md` (from the lists below) and commits it.
2. **Tester**: checks from the card, each seen red, no product code but stubs. The lead reads them before the builder starts: do they fix the card, or something easier?
3. **Builder**: the code that makes them green, inside the card's files. A check that seems wrong is reported, never edited.
4. **The lead's review**, for every card, in this order — a card is accepted only after the last step:
   1. the diff line by line: correctness, removed behaviour, callers, Windows; for U1 also «what leaves the PC», for O2 and O3 «what gets into the base»;
   2. the full gate, run by the lead;
   3. mutants over the changed lines, then 5–10 planted mistakes a person would make;
   4. a finding becomes a failing check first, then a fix — by the same builder, or by the lead if it is a few lines.
5. **Commit and push after every accepted card**: a container was lost once with a day's commits in it.
6. The end of a release: `/code-review high` over the whole diff, docs, merge, release, both workflows green, the size in `PROGRESS.md`.

At most two workers at a time, each in its own worktree; a second pair starts only when its files don't meet the first one's. **When a usage limit stops a worker**, its work is in its
worktree: the lead resumes the same worker after the limit renews (a scheduled check-in wakes the session), it doesn't start a new one.

```
1.11.0   L0 ─┬─ S1 ── S2 ── S3 ──┐
             └─ U1 ─────────── U2 ┴─ final review ── release
1.12.0   L1 ─┬─ O1 ──────┬─ O3 ── O5 ─┐
             └─ O2 ── O4 ┘            ┴─ final review ── release ── measured on the real base
```

U2 waits for S3: both change `ui/board.slint` and `src/app.rs`. O3 needs O1 and O2; O4 needs only O2.

---

# 1.11.0

## L0 — lead: what the cards share

- `src/settings/mod.rs`, after our five fields and in this order: `SilentDays` (whole number, 5), `CheckUpdates` (yes), `SkippedVersion` (empty; not written while empty). C#'s fields are not
  touched; absent, null or a wrong type = the default. `tests/settings_write.rs` learns the three names.
- Stubs with the signatures below. `AGENTS.md` → «Lines nobody crosses»: one more allowed request — `GET` to `api.github.com`, nothing about the user in it.

## Card S1: «silent for N days»

- **Goal.** One rule says for how many days a ticket has been silent after us; `OPEN.md` names such tickets.
- **Rule.** Silent = the ticket is `live` and not `outdated`, and the last public word is `Role::Me` or `Role::Executor`. Days are calendar days between that word's date and today, as the age on a
  card. The requester's word, a participant's, nobody's, a word without a date → not silent.
- **API** (`src/knowledge.rs`):
  `impl InBase { pub fn silent_days(&self, today: NaiveDate) -> Option<i64> }`;
  `open_index(cards, columns, of, silent: Silent)`, `pub struct Silent { pub after: i64, pub today: NaiveDate }`.
- **`OPEN.md`.** After «Последним написал участник…»: `Молчат 5 дней и дольше — 15, с самых давних: #…`. No day counts of single tickets: the text may change once when a ticket crosses the
  threshold, not every day.
- **Settings window**: the field «Молчат, дней» beside «Просрочена через», 1–90, the same error text as its neighbour.
- **Files.** tester: `tests/knowledge_open.rs`, `tests/golden/open.md`, `tests/settings_form.rs`; builder: `src/knowledge.rs`, `src/autoexport.rs` (the call only), `src/settings/form.rs`,
  `src/app/settings.rs`, `ui/board.slint` (the settings window only).
- **Checks.** (1) every role, live / closed / handed over / outdated; (2) 23:59 and 00:01, the day the clocks change; (3) exactly the threshold; (4) order, no line when there are none; (5) two passes on the
  same day give the same text; (6) the form: 0, 91, letters, saved and read back.
- **Acceptance.** `python3 tools/gate.py --rust --quick --tests knowledge_open autoexport_open settings_form settings_window`; no surviving mutant in the changed lines of `knowledge.rs`.

## Card S2: from the pass to the board

- **Goal.** After every pass the board knows whose the last word is in each open ticket: no new request, no new field in `tickets.json`.
- **How.** `open_part` already reads each ticket's file for `OPEN.md`. It returns what it read: `Report.known: HashMap<i32, InBase>`. The window keeps it in `State.known` and builds
  `CardData.silent` («молчат 12 д», empty below the threshold) in `card_data`.
- **Rules.** (a) A pass that was stopped, failed for a ticket or had no open part leaves the former knowledge of that ticket; (b) another base folder or server, or the personal mode → forgotten at once;
  (c) a card deleted or renumbered meanwhile is ignored; (d) days are counted at drawing time, so at midnight and after sleep the number is right without a pass; (e) a read-only board makes no pass and
  shows nothing; (f) a conversation read in the panel is newer than the file: a requester's word there takes the mark away at once.
- **Files.** tester: `tests/silent_board.rs` (new, window, one scenario list); builder: `src/autoexport.rs`, `src/app.rs`, `src/app/autosync.rs`, `src/app/apply.rs`, `src/app/panel.rs`.
- **Checks.** One per rule (a)–(f), and: the requester answers → the next pass removes the mark; the number of requests of a pass is the same as before.
- **Acceptance.** gate `--tests silent_board autoexport_open autosync_app settings_apply board_panel`; planted mistakes for each rule are caught.

## Card S3: the mark and the button

- **Goal.** The user sees silent tickets and can look at them alone.
- **Card**: in the bottom line, after the priority — a clock and «молчат 12 д», secondary colour; reaches a screen reader. A long title and all marks at once still fit at 960 px.
- **Toolbar**: a toggle «Молчат · 15» after the priority list, only when there are any; pressed — only these cards, in the board's order; pressed again, `Esc` on the board or the last one gone — everything
  back. Works together with the search line and the priority. New `icons/clock.svg` in the style of the others.
- **API.** `Filter.silent: Option<HashSet<i32>>` (`src/board.rs`), `CardData.silent: string`.
- **Files.** tester: `tests/silent_look.rs` (new), a line in `tests/board.rs`; builder: `ui/board.slint`, `src/board.rs`, `src/app.rs`, `examples/shot.rs`, `ui/icons/clock.svg`.
- **Checks.** (1) mark shown and hidden; (2) toggle, count, combination with search and priority; (3) the last silent card answered while the toggle is on; (4) drag and arrow keys under the filter;
  (5) nothing of it in the personal mode; (6) narrow window, 125 % and 150 %, partial repaint equals the full one.
- **Acceptance.** gate `--tests silent_look board board_look board_window repaint own_board`; the lead accepts the picture from `shot`.

## Card U1: ask GitHub for the latest release

- **Goal.** A function answers «there is a newer version, here is its page» — and nothing else can come out of it.
- **API** (`src/update.rs`, new):
  `pub struct Release { pub version: String, pub url: String }`;
  `pub fn newer(body: &str, current: &str) -> Option<Release>`;
  `pub fn check(api: &str, current: &str) -> Result<Option<Release>, String>`; `pub fn due(last: Option<Date>, now: Date) -> bool`.
- **Rules.** `GET {api}/repos/Ignatii1/TechSupportTicketManager/releases/latest`; headers only `Accept` and `User-Agent: TicketBoard` — no version, login, computer name or cookie. 10 s, 256 KB at most, no
  redirect. Versions are compared by numbers (1.10.0 > 1.9.0); a draft, a pre-release, an odd tag → none. The page's address is used only if it starts with
  `https://github.com/Ignatii1/TechSupportTicketManager/releases/`: the program opens it in a browser. Once a day; a failure is not shown and written to `errors.log` once per run.
- **Files.** tester: `tests/update.rs`; builder: `src/update.rs`.
- **Checks.** (1) comparison table; (2) broken, empty, huge, slow answer, 403 (GitHub's limit is 60 requests an hour per address), 404, a redirect; (3) a foreign address in the answer; (4) the exact bytes of
  the request; (5) `due`: never asked, 23 h, 24 h, the clock set back.
- **Acceptance.** gate `--tests update`; no surviving mutant in `src/update.rs`.

## Card U2: the notice

- **Goal.** The user learns about a new version and gets to it in one click.
- **Window.** A strip under the toolbar: «Вышла версия 1.12.0», «Что нового» (the release page in the browser), «Пропустить эту версию», ×. × — until the next start; skipped — until a newer one.
  «Настройки» → «Сообщать о новых версиях», on by default. The program never downloads or replaces itself.
- **When.** A minute after the start and then once a day, in a thread. Not in the personal mode (it promises «no request at all»), not on a read-only board.
- **Files.** tester: `tests/update_window.rs` (new); builder: `src/app.rs`, `src/app/update.rs` (new), `src/app/settings.rs`, `src/app/apply.rs`, `ui/board.slint`.
- **Checks.** (1) shown, opened, closed, skipped, a still newer one appears again; (2) the switch off, the personal mode, read-only: not one request; (3) a late answer after switching off; (4) the strip
  doesn't take the focus or move a card being dragged; (5) narrow window.
- **Acceptance.** gate `--tests update_window settings_window own_switch`; the picture.

---

# 1.12.0

## What is known already (measured 2026-12-24)

- **Windows' own recognition works from our kind of program.** The documentation promises it only to packaged apps, so it was tried on GitHub's Windows Server 2025 from an unpackaged process with made-up
  lines in the fonts of 1C windows. No key, no network, nothing leaves the PC. The crate `windows`, which we already use, has the interfaces.
- **Enlarging helps, and is part of the design:**

  | Font | as it is | ×2 | ×3 |
  |---|---|---|---|
  | Tahoma 8 | 83 % | 91 % | 96 % |
  | Segoe UI 9 | 88 % | 96 % | 96 % |
  | Arial 10 | 85 % | 96 % | 98 % |
  | Segoe UI 12 | 95 % | 95 % | 93 % |

  20–50 ms a picture. Mistakes are mostly in digits and codes («ХИ147212» → «хинпп»): the words are good for finding a ticket, **a number from a picture is not to be trusted**, and the agent is told so.
- **The base**: 1 859 pictures in 480 tickets, half are 1410×607 or smaller, median 120 KB; 36 are `.webp`, which Windows may not decode. The whole base is minutes of work, done once.
- **Not known**: how it reads *real* screenshots. That is measured after the release, see «The measure».
- Russian recognition comes with a Russian Windows; elsewhere it is an optional component. On GitHub's machine installing it took 15 minutes, so the usual CI run checks the real engine in English only.

## L1 — lead: what the cards share

Settings field `KnowledgeImageText` (on); stubs; `windows` features `Media_Ocr`, `Graphics_Imaging`, `Storage_Streams`, `Globalization`; a word to the base's agent before the release
(the text is at the end of this file).

## Card O1: reading one picture

- **API** (`src/ocr.rs`, new): `pub fn ready() -> Result<(), String>` (is there Russian recognition; if not — what to install, in the words of Windows' settings);
  `pub fn read(path: &Path) -> Result<Vec<String>, String>` (lines, top to bottom). On Linux both say «только Windows». The callers get a function they can replace, as `Shell` does.
- **Rules.** png, jpg, jpeg, jfif, bmp, gif (first frame), webp if Windows can. Enlarged so that the longer side is at most 6 000 px: ×3 up to 2 000 px, ×2 up to 3 000, otherwise as it is; the limit of the engine
  (10 000) is asked, not assumed. Its own thread with its own COM. A broken, empty or locked file is an error, never a panic: a panic ends the program in release.
- **Files.** tester: `tests/ocr.rs` (the size rule everywhere; on Windows — the real engine on an English picture drawn by the test); builder: `src/ocr.rs`, `Cargo.toml`.
- **Checks.** (1) scale for each size; (2) no Russian component; (3) a 0-byte, cut and renamed file, a file held by another program; (4) 200 pictures in a row: memory comes back; (5) the real engine on CI.
- **Acceptance.** gate `--tests ocr`, then a run of `rust.yml` on the branch: the engine's checks can be green only there.

## Card O2: the file with a ticket's texts

- **Goal.** `texts/<month>/<ticket>.md` in the base: what is written on each picture of the ticket.
- **Format.** Properties (`id`, `source: intraservice`, `format: 1`), a line that this is recognised text and that numbers in it may be wrong, a link to the ticket, then per picture `## <file id> — <name>` with a
  link to it and the lines. The text goes through `mask` and `escape` like every other text of a ticket. A picture without words is listed as «текста нет» — it is done, not forgotten.
- **API** (`src/export/texts.rs`, new): `pub struct Shot { pub file: i32, pub name: String, pub size: u64, pub lines: Result<Vec<String>, String> }`; `pub fn format(…) -> String`; `pub fn parse(&str) -> Vec<Shot>`;
  `pub fn text_of(dir, ticket_file) -> Option<String>`.
- **Files.** tester: `tests/texts.rs`, `tests/golden/texts.md`; builder: `src/export/texts.rs`, `src/export/table.rs` (two lines of `SCHEMA.md`).
- **Checks.** (1) the golden file; (2) what is written reads back the same, on generated input; (3) headings, links, html, plugin commands and passwords inside the recognised text; (4) someone else's file at that
  place is not touched; (5) names with brackets and quotes; (6) `SCHEMA.md`: the folder, and «don't trust the numbers».

## Card O3: the queue in the background

- **Goal.** Every picture of the base gets its text without the user noticing the work.
- **Rules.** After the open part of a pass: tickets of the board first, then the newest months. At most 100 pictures or 60 s a pass, one thread of low priority, never while an export writes the base. A picture is done if its
  id and size are in the ticket's file; a changed one is read again, a removed one leaves the file. Read errors are kept with their reason and tried once more after a new version of the reader, not every pass. «Остановить»
  and closing the program take effect within one picture. The file is written once per ticket, atomically. No Russian component → nothing is read, one line in the journal.
- **Files.** tester: `tests/texts_queue.rs`; builder: `src/export/texts_queue.rs` (new), `src/autoexport.rs`, `src/journal.rs` (one kind of line).
- **Checks.** (1) order and both limits; (2) stopped in the middle, continued, nothing twice; (3) a ticket exported meanwhile; (4) a locked, broken, vanished picture among good ones; (5) the switch off, read-only, the personal
  mode; (6) two passes without news write nothing and make no commit; (7) 5 000 pictures: the walk alone under a second.

## Card O4: found by `Ctrl+K`

- **Goal.** «родителя» typed in `Ctrl+K` finds the ticket whose only such word is on a screenshot.
- **Rules.** `line_of` takes the words of `text_of` too; the mark of a ticket in the index covers both files, so `VERSION` becomes 2 and the index is built once again. The preview gets the section «Текст на снимках», after the
  correspondence. Words from pictures rank below words of the title.
- **Files.** tester: `tests/base_index.rs`, `tests/palette_base.rs`; builder: `src/export/index.rs`, `src/app/palette/base.rs`, `ui/palette.slint`.
- **Checks.** (1) found, not found after the text file is gone; (2) only the text file changed → the ticket is read again; (3) an index of version 1; (4) the preview; (5) speed on 20 000 tickets as in 1.8.0.

## Card O5: progress and the switch

- **Window «База знаний»**: a tile «Снимки — прочитано 1 200 из 1 859», a switch «Читать текст на снимках», and when Windows lacks the component — what to install and where, in one sentence.
- **Files.** tester: `tests/centre_texts.rs` (new); builder: `src/centre.rs`, `src/app/centre.rs`, `ui/centre.slint`.
- **Checks.** (1) numbers during and after the work; (2) the switch, live; (3) no component; (4) read-only; (5) narrow window, repaint.

## The measure — lead, after the release

Before the release the lead picks 30 real screenshots with an error message from the base (read access; the list and the expected lines stay out of this public repository) and writes down the main line of each.
When the program at work has filled `texts/`, the same lines are looked up there. **24 of 30 found by two of their words → it stays as it is.** Fewer → the pictures are looked at: scale and contrast first; if that
doesn't help, the agent reads the pictures itself and writes the same files — the format (O2) and the search (O4) don't care who wrote them.

---

# Risks

| Risk | What is done |
|---|---|
| Real screenshots read worse than drawn ones | The measure above; O2 and O4 are useful either way |
| Windows changes its mind about unpackaged programs | `ready()` says so, nothing else breaks; the check on CI notices first |
| The work network lets GitHub through only by a proxy | The notice stays silent, one line in `errors.log`; the program works as before |
| A password on a screenshot becomes searchable text | `mask`, as everywhere; the pictures already lie in the same private repository |
| Two cards change one file | The order above; L0 and L1 take the shared lines first |
| Cards look done and aren't | Red checks before code, mutants after, the lead reads every line |
| None of it has been seen on Windows by the user | Each release adds its item to the list in `PROGRESS.md`; 1.11.0 asks for ten minutes at the PC |

# Decided without asking

Five days as the threshold (a setting); no day counts in `OPEN.md`; the notice only tells and never installs; the personal mode asks GitHub nothing; screenshots are read for all tickets of the base, not only open ones; the text lies in its
own folder, so no existing file changes.

# For the agent of the base, before 1.12.0

> TicketBoard 1.12.0 добавит в базу папку `texts/ГГГГ-ММ/<номер>.md`: распознанный текст снимков заявки, файл на заявку. Её пишет и перезаписывает программа, как `tickets/`. По словам в ней можно искать; номерам и кодам не верить —
> смотреть на сам снимок. Остальные папки и файлы не меняются.
