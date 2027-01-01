# The Rust app: the knowledge base: export, `OPEN.md`, git, the window «База знаний», pictures

The rules word for word as the rounds left them; where the code is now — `docs/map/rust.md` (since 1.20.0 the window's code is split finer than the sections say).

## 1.1.0: the knowledge base by itself — open tickets, OPEN.md, git push (`src/knowledge.rs`, `src/git.rs`, `AutoExport::open_pass`)

- Rules (`src/knowledge.rs`, `tests/knowledge_open.rs`): `open_cards(&Board)` — cards not in «Готово» with an
  Intraservice number, board order; `open_index(cards, columns, of)` — the text of `OPEN.md` (golden
  `tests/golden/open.md`): a section per column (all three, empty too), a line per ticket — number and title (requester
  text: `export::escape` + `[`/`]` escaped) linking to its file (`<path>` destination), priority, unread comments; no
  time in it, so an unchanged board doesn't make a commit every pass.
- Settings `KnowledgeOpenTickets`, `KnowledgeGitPush` (`settings/mod.rs` `OURS`): Rust-only, written right after
  C#'s 25 fields; absent, null or not a bool = **on**; C# reads past them and drops them on its own save (then on again).
  `tests/settings_write.rs` compares the C# part (`csharp_part`) and requires ours in that place.
- git (`src/git.rs`, `tests/git_sync.rs` — real git in temp dirs, a bare repo as the server): `Git::sync(dir, message,
  subfolder_ok)` → `NotRepo` / `Nothing` / `Pushed { commits }` / `Failed(text)`. Which repo: the KB folder is its top
  level, or — `subfolder_ok` (a folder the user chose) — a subfolder of an **Obsidian vault** (`.obsidian` at the top).
  The default folder inside a bigger repo → NotRepo (quiet: nobody chose it); a chosen folder inside a non-vault repo
  → Failed with what to do (a KB inside a company code repo is never pushed, and the user is told). Branch by `symbolic-ref` (works on a fresh clone of an
  empty repo; fails = detached HEAD → Failed, no commit). `status --porcelain -- .`, `add -A -- .`, `commit -m … -- .`
  (only the folder's paths; `-c commit.gpgsign=false` — an automated commit must not wait for a GPG window). Upstream from `branch.<b>.remote/merge`; missing → the `git push -u` hint on every pass.
  Unpushed = `@{u}..HEAD`, or all of `HEAD` when the server branch doesn't exist yet. Guard: `log -z --name-only
  --no-renames` of those commits — any path outside the folder → Failed, no push (a fetched upstream change isn't «own»;
  a move from outside shows its deletion). Push `HEAD:<merge>` to `<remote>` only. Rejected → the whole repo must be
  clean (untracked don't count) → `fetch` + local `rebase @{u}` → push again; a stopped rebase → `--abort` + conflict
  text, other failures → git's text. Never `--force`, never a stash. Processes: `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`, null
  stdin, `CREATE_NO_WINDOW`. Limits: network steps (push, fetch) `timeout` (120 s); local steps 5× that (10 min — a slow
  `add` on a big base is waited for, a hung hook or GPG window isn't forever); a killed `add`/`commit` → its
  `index.lock` removed, a killed `rebase` → `--abort`. `scheme://userinfo@` → `scheme://***@`.
- The pass (`AutoExport::open_pass`, `tests/autoexport_open.rs`): after the closed `pass`, on the same worker thread.
  `open_can_run` = (open || push) and minutes > 0, a client, a writable board; `any_can_run` = closed or that — the
  timer, `auto_export_now` and `export_can_run` use it. Open part: rows from `OpenWork.rows` (the window's
  `State.known_rows`, filled in `auto_synced` from the «my open» list and re-read tasks), else `get_task` (≤ `BUDGET`
  per pass): a ticket's own error (HTTP 404 deleted, 403 no access) → «не прочитано N» in the tail, logged once per
  ticket, the rest goes on; anything else (5xx incl. 500, network, 401) is an outage: no more card reads (known rows
  still collected, so OPEN.md keeps their links) and the part fails. `export_rows`
  (`listens: false` — only cost: no attachment-volume walk); a failure is a row not in `result.current` (as
  `run_pass`), never `result.error` (it carries notes). `OPEN.md` written atomically only when its text differs
  (`path_of` = `file_in_base` Present/Stale). Then git if push is on: `subfolder_ok` = `KnowledgeDir` set by the user;
  the data dir inside or equal to the KB folder → never pushed (settings.json), logged. Tray tail («открытых обновлено N» / «открытые свежие» /
  «открытых нет», «в GitHub ✓» / «GitHub: не отправлено — …»; `pass_line` joins it to the closed line); open-part and
  git errors logged once per distinct text. Settings window: two CheckBoxes + notes in the knowledge-base part
  (`tests/settings_knowledge.rs`); `examples/shot.rs` writes `settings-full.png` (the whole window). App level:
  `tests/open_app.rs` (an open card → its file, OPEN.md, the tray line), `tests/settings_knowledge_midpass.rs` and
  `tests/settings_knowledge_midpush.rs` (a switch changed mid-pass stops the running pass: no mark back, no push).
  `tests/settings_apply.rs` checks C#'s `ApplySettings` with the two Rust-only switches off.
- Not verified here: git on Windows (Credential Manager prompts, `CREATE_NO_WINDOW`), the real user repo.

## 1.5.0: the window «База знаний» (`src/centre.rs`, `src/app/centre.rs`, `ui/centre.slint`)

The fifth window of the app (created last: checks count windows by five). Decisions: `docs/HISTORY.md` 2026-12-23 1.5.0.
- **Words and numbers are pure rules** (`src/centre.rs`): `lines` (a pass → journal lines), `Journal` (newest first, 200, an empty pass that
  says the same only moves the time), `tiles`, `rows`, `why_not`, `troubles`, `moment`. The window only paints `Tone`s.
- **A pass reports what it did**: `AutoExport` fills `Report` (`Part { written, error, skipped, more }` for closed and open, the git
  outcome, the server rows it checked by) next to the tray line, whose words stay as they were. `written` is what `export_rows` wrote
  **and** what is now current: a ticket whose attachment doesn't come is rewritten every pass and would be «обновлена» forever.
- `Message::ExportEnded` — posted by the thread's guard after «busy» is off, also when the pass had nothing to say (and on a panic): the
  window's buttons come back by it, not by the outcome. «Busy» includes the auto-sync stage before the pass (`export_after`).
- «Отправить в GitHub сейчас» — `AutoExport::push`: `Git::sync` by the same rules and the same refusals, the switch may be off; shares the
  «busy» flag with a pass, so the two never meet in one folder. Its outcome corrects only the GitHub part of the tray line (`with_git`).
- **Reading** (`look_at_base`): a thread walks the folder (`files::volume`), finds the open tickets' files (`files_in_base`) and asks git
  (`Git::state`: `status`, unsent commits, the last commit on the server — no lock on the index, no network). On opening, after a pass, a
  push, an export, new settings; never for a hidden window. `generation` drops an answer about a former folder; `Centre::forget` — another
  account or folder: journal, numbers and rows go.
- A stopped pass still reports what it wrote and sent (`Part::cut`, `Report::cut`); only the tray line and the mark are dropped. A log line belongs to
  its folder and account: `ExportStart::still` for passes and pushes, `Centre::base` for «В базу знаний», the export's folder for the search window.
- Fresh for the windows is «not older than the row» (`files_in_base`): the row may have been read before the file was written. The agent's
  request keeps C#'s «equal» (`file_in_base`).
- `Centre::mark` — the export mark forgotten by the switch «закрытые»: put back if the switch returns for the same folder, account and reach.
- `repaint::come_forward` — a window a person asked for: shown, unminimized and focused through winit (`show` on a shown window does nothing);
  `on_screen` — without taking the focus (a question that came by itself).
- The three switches are the settings themselves: saved, then `apply_settings`, and shown in an open «Настройки» form — its «Сохранить»
  would bring the old value back.
- Checks: `tests/centre.rs` (rules), `centre_folder.rs`, `git_sync.rs` (state), `autoexport_{app,open}.rs` (reports, push), `centre_window.rs`,
  `centre_pass.rs`, `centre_push.rs`, `centre_settings.rs`, `centre_layout.rs`, `centre_review.rs`, `repaint_centre.rs`. Pictures: `centre-*.png`.

## 1.10.0: whose turn it is, in `OPEN.md` (`src/knowledge.rs`)

- **Everything comes from the ticket's file** the same pass has just written (`InBase::read`: status, `last_word`, the answer's stamp); no request more. `of` in
  `open_index` gives it, `None` — no file yet.
- **The last word** (`last_word`): the last record that is not internal, not empty and not `automatic` (the robot `IntraService`, «Пользователь … согласовал заявку» — the
  one rule for `solution` too). The role in this order: `Me` (the current user's name), `Executor` (even if the ticket is his own), `Requester`, `Other`. «Ход за нами» —
  `Requester` or nobody at all (waiting since the ticket was created, and the requester is neither me nor an executor); `Other` is named in a line of its own: a colleague
  or a second requester, only the words tell. Both only in a `live` ticket: not closed (`ClosedStatusNames`) and mine — or nobody's; my name unknown → not hidden.
- `outdated` — the ticket changed and could not be exported this time (`Place::Stale`): the link stays, the status and the turn of an old file are not told.
- **No «N days ago»** in the text: it must change only when the board or a ticket does, or every pass is a commit. An answer older than the last word: the file's time is when
  git brought it, later than it was written, so «написан до последнего слова» may be missed but is never false.
- The words are data: one line, 120 characters (`cut_at_word`), `inline` (as titles), passwords masked again after joining the lines.
- **No ticket file is rewritten** for the robot: all its records are signed `IntraService`, `SCHEMA.md` says so. `tickets.csv` has `exported`; checks drop it, like `solution`,
  before comparing with C#.

## 1.12.0: words on screenshots (`src/ocr.rs`, `src/export/texts.rs`, `src/export/texts_queue.rs`)

- **Reading one picture** (`ocr.rs`): Windows' own recognition, `Reader { ready, read }` — replaceable, as checks and Linux have no engine. The bytes go to `BitmapDecoder` through memory
  (the kind is told by the content, the file isn't held), enlarged ×3 up to 2000 px, ×2 up to 3000 (small fonts: 83 % → 96 % of characters), put on white (a transparent background
  is usually black), EXIF turned. COM is switched on once per process (`CoIncrementMTAUsage`). `Failure::Picture` — bad for good, written down; `Failure::Reader` — the reading itself.
- **The file** (`texts/<month>/<ticket>.md`): the golden file `tests/golden/texts.md`. Ours = `source: intraservice`, `format: 1` and the title line; anything else at that place is not touched.
  A line of a picture is a line of the file; `mask` runs over the lines glued, `escape` and `block` keep any line from becoming markup; `format(parse(x)) == x`, so the queue may
  rewrite a file for ever. Read it with `words_of` (search, preview), never by hand.
- **The queue** (`texts_queue::run`, called by `AutoExport::read_pictures` after the push, so OPEN.md isn't delayed): no memory between passes — what is in the files is done. 300 pictures or 60 s a pass;
  board tickets, then new months. «Couldn't read» is never «gone»: a folder that can't be listed keeps its texts; a file that doesn't open is skipped whatever the reader said
  about it — one locked picture must not stop the queue for ever. News is told by comparing `Shot`s, not texts (ten times cheaper).
- **The search**: a field of its own in `base-index.tsv` (`VERSION` 2), the mark of a ticket covers both files. Words on pictures find a ticket but rank below its own text: screenshots are
  full of «Файл», «Сервис». `Hit::by_picture` → «слова на скриншоте».
- The quality on 36 real pictures of the user (2026-12-28): both words of the main line found in 32; codes and numbers exact in 22 only — never build on a number read from a picture.
- In the windows the word is «скриншоты» (the user did not understand «снимки»); the files of the base keep «снимки».

## 1.24.0: words of tables (`src/tables.rs`, `src/tables/{xlsx,xls}.rs`, `src/compound.rs`)

- `tables::words(name, bytes)` beside `mail::words`: the same queue, the same file, the section «[Таблица](<…». `texts::is_exact` = a letter or a table: no recognition needed, and **numbers from them may be believed** (`exact_words_of`), from pictures not.
- The kind of a file is told by its first bytes, not by its name. `.xlsx` — an archive read by its directory at the end (`Zip`), `miniz_oxide` with a limit (64 MB unpacked; over it — the beginning), then a small scanner of markup (`Pieces`): prefixes, CDATA, `>` in quotes.
  `.xls` — records of BIFF8 in a compound file (`compound.rs`, shared with Outlook's letters); the shared strings are torn between records anywhere, each continuation has its own width of a sign (`Parts`).
- Excel writes control characters as words: `_x001D_` is the separator in a marking code, and the crypto tail is behind it. Decoded first, cut after (`without_tails` in `Sheet::add`).
- A number is shown by the format of its cell (`Look`): a date, zeros in front, or as it is. From 10¹⁵ up — with an exponent: Excel doesn't keep the last digits, and it must not pass for a package's number.
- **The file comes from a stranger and is read by itself**, so memory is taken for what goes into the words, never for what the file promises: shared strings are borrowed (`Cow`), a full sheet only counts its rows (`Sheet::full`), one limit of unpacking for the
  whole archive, zeros of a format at most 30. A failed allocation would end the program, and at every start again. A panic in one file is caught in the queue (`catch_unwind`): it is written down as unread, the rest go on.
- **A cell stands under its own heading**: by the address in the file, inner empty cells stay, columns empty in the whole sheet go (`Sheet::lines`). A password is hidden in the next cell and under its heading in the first row (`is_password`).
- The separator of a marking code is written in a dozen ways (`<GS>`, `^]`, `_x001D_`…): `clean` turns them into the sign itself, and the tail is cut from the whole joined line — its fields stand in the next cells too (`marking::field_at`).
- Limits: 500 rows of a sheet, 60 KB of words of a file (`ROWS`, `SIZE`), letters and tables share `FOR_EXACT` in the texts' file. Lost shared strings are «?», a file read not to the end says so.
- **The card** (`app/similar.rs::attached`): the thread that looks for similar tickets also takes the numbers from the letters and tables of the open ticket (`Numbers::sample`: the first 201 of each kind — by the 201st «первые 200» is said) into `marking.attached`, by ticket: an answer of the marking system comes when another card is open; `marking::texts_of` adds them — so «Запросы 1С» and «Маркировка» see them.
- Checks: `tests/tables.rs` (files written by real programs: `tests/golden/tables`, `make.py`), `tests/tables_base.rs` (the queue), `tests/queries_app.rs` (the card).

## Layer 4.1: the ticket's text as the agent gets it (`src/export.rs`; the search window's preview and «Копировать»)

The text is the knowledge-base file's text (format 8, `FORMAT_VERSION`) — C# `KnowledgeExport.Format.cs`, `.Secrets.cs`,
`.History.cs`, `ClosedExport.cs` `Myself`. Checks: `tests/export.rs` and the parity tables `export-mask`,
`export-escape`, `export-text` (the C# code writes the answers; server dates carry an offset, so no answer depends on the
machine's zone); `tests/export_read.rs` (the read).
- `mask` = `Secrets.Mask`, `escape` = `Escape` (+ `inert`, `tags`, `containers`), `one_line`, `machine_date`/`revision`
  (`MachineDate`), `facts`/`role_of` (`TicketHistory`), `with_details`/`row_of`, `format`. No regex: small scanners over
  `char`; lengths and cuts in UTF-16 units, as `string.Length` (the 20-unit gap of `mask`, the 300-unit closing comment).
- .NET classes by hand: `letter` = `\p{L}` (BMP only — .NET sees a sign beyond BMP as two halves; Alphabetic minus
  numbers, circled letters and a few marks), `is_word` = `\b`'s word sign; a doubtful sign is NOT a word sign, so a
  password next to it is hidden (only the hiding direction may differ from C#: «⚠️Пароль: 1» is hidden here, not there).
  Deliberate differences, all towards the safe side: `visible` also strips invisible signs beyond BMP (tag characters —
  C# `Attachments.Visible` tests UTF-16 units and keeps them: a gap in the C# app); a fence after an invisible sign or
  after a non-ASCII list number isn't escaped (it isn't a fence in Markdown either; C#'s culture-aware `StartsWith`
  escapes it).
- `Client::read_lifetime(id, max_pages)` = `ReadLifetimeAsync`; `export::build` = `BuildAsync` (card, then all pages,
  then `format(with_details(row, card))`; no retries — those belong to the file export, 4.2).

Window (`src/app/finder.rs`, checks `tests/finder_copy.rs`): the preview of the selected row is that text
(«Не удалось прочитать заявку:\n…» when it can't be read); «Копировать» puts the selected row's text into the clipboard
(`clipboard::set_text` on Windows; `App::use_clipboard` in checks) — the text on screen is reused while the row has the
same, present `changed` and the text is younger than 3 min (`TextTtl`; `App::use_text_ttl` in checks); «кто я» is read
once per client (a failed read is asked again), closed names come from the settings; `use_client` stops a running copy
(«Остановлено, в буфер ничего не положено.»). One selected row only (C# copies up to 30) — multi-select comes with 4.2.

## Layer 4.2: «Выгрузить выбранные» — the knowledge base's files (`src/export/files.rs`, `src/export/run.rs`)

One knowledge base for both apps: the prototype writes exactly what TicketBoard.exe writes, and each sees the other's
files as its own and current (the parity review walked renamed tickets, other months, older formats, attachments
downloaded by C#, user notes, corrupt files, MAX_PATH). Writes only while the board is its own (`store` is Some); a
read-only board refuses («Доска только для чтения: …») and «Открыть» creates nothing.
- `files.rs` (checks `tests/export_files.rs`, parity tables `export-names`, `export-place`, `export-props`,
  `export-index` (C# builds the indexes in a temp folder; the date is masked), `export-disk-names`, `export-size`,
  `export-file-text`): `file_name`/`place_of`/`shard_of` (`tickets/<yyyy-MM>/<id> — <title>.md`, MAX_PATH 250 in UTF-16
  units), `read_props`/`unquote`, ours = `source: intraservice`, current = `format` + `revision` + attachments in the
  base (`files_in_base`), scan by the `^\d+( — .*)?\.md$` pattern (a number beyond i32 still counts in the root index,
  as C#), attachments already in `files/`/`files-lfs/` linked with their size (renamed to today's disk name), the missing ones
  downloaded since 4.4 (below); `write_atomic` (temp `.<4 hex>.tmp` beside, 100/300/1000 ms on a busy
  file; the retry is checked through `write_atomic_with`, which takes the write, the rename and the pauses — a busy file
  can't be made on Linux), temps older than 10 min swept, `*.tmp` appended once to `.gitignore` inside a git repository
  (read leniently: cp1251, BOM), `write_indexes` (month and root `_index.md`, then the table and the guides — 4.3). Ignore-case = ordinal (per-unit simple upper
  case), as .NET `OrdinalIgnoreCase`: σ/ς and the Kelvin sign decide the same as C#.
- `run.rs` (checks `tests/export_rows.rs`, unit tests at its end; parity tables `export-rate` (`RateMeter`),
  `export-span` (`HumanSpan`), `export-progress` (`ProgressLine` — C# took it out of `Job.Report` for the table) in
  `tests/export_progress.rs`): `export_rows` = `ExportRowsAsync` — 4 workers, unchanged skipped, card +
  whole lifetime with retries (`Options`: 2, 5, 15 s; 500 once), the breaker (401; 30 network, 100 × 500, 25 refusals
  without a success, 10 unwritten files — in a row), progress ≤ 4 a second («Выгружено N из M · … · осталось ~…»),
  stop, written files checked after 3 s («Проверяю, что файлы на месте…»), indexes at the end; `summary` = C#
  `Summary`. Deliberate differences: no writer queue (one export at a time in the window), no `MigrateFlat`, no
  «Смотрю, что уже выгружено…» line, a request in flight isn't aborted by «Остановить» (it finishes), a root index isn't
  rewritten when a month folder can't be listed, a case-only rename of an attachment is left as is.
- Window (`src/app/finder.rs`, checks `tests/finder_export.rs`): several rows (click, Ctrl, Shift, Ctrl+Shift adds; the
  preview — the row just added, else the last still picked), «Копировать (N)» ≤ 30, four at once, «кто я» once;
  «Выгрузить выбранные (N)», the folder from `KnowledgeDir` (empty — `knowledge` beside the data; edits live until exit),
  «Открыть» through the shell (not a program named explorer), «Остановить»; a client change stops copy and export and
  doesn't keep the old server's user. «Остановить» during copy says «Останавливаю — дочитываю начатое…» and keeps the
  window busy until the reads in flight end (ureq can't abort them; C# cancels), then «Остановлено, в буфер ничего не
  положено.»; copy's «Первая ошибка» is the first to arrive (C# `errors.Add`), the texts stay in row order; a click on
  the row whose preview failed reads it again, on a shown or loading one — doesn't.

## Layer 4.3: «Выгрузить найденные» and the base's table (`src/export/table.rs`, `export_found` in `src/export/run.rs`)

- `table.rs` = `KnowledgeExport.Table.cs` (checks `tests/export_table.rs`; parity tables `table-cell`, `table-records`,
  `table-row`, `table-date`, `export-table` (files of the base → `tickets.csv` byte for byte), `table-schema`,
  `table-agent`): `tickets.csv` — BOM, `;`, CRLF, the C# columns in order, `cell` (`'` before `= + - @` and a leading
  tab — formula injection; `;`, a quote or a line break → in quotes), `records` (the reader of the old table; an unclosed quote → the table is rebuilt
  whole), `read_date` (only the export's own form `гггг?мм?дд[(T| )чч:мм…][±ч[ч][[:]мм]|Z]` — ponytail; C#
  `TryParse` takes more), `row` (front matter → line; lists `["a", "b"]` → «a, b»). `write`: months touched by this run
  or newer than the table are re-read, the others are copied from the old table as they are; old table missing, other
  columns or broken → built whole; a file in its place that isn't ours → left alone; the table not behind → not written;
  its mtime = the moment its write began (`files::write_atomic_from_start`), so a file that lands during the write makes
  the next export re-read that month; stop or a tripped breaker (`write_indexes` takes «cancelled?», the run passes
  `Job::cancelled` — C# `Abort`) → not built (the old one stays, the next export catches up); a busy error while building
  (a month or the old table held by Excel, an antivirus) → built again after 100/300/1000 ms, as C# `WriteAtomic`; built
  as a string in memory (ponytail: tens of MB at tens of thousands of tickets). `write_guides`: `SCHEMA.md` (columns + rules, no date inside)
  rewritten when its text differs and it is ours (`SCHEMA_MARK`) — the user's own is left with a note; `CLAUDE.md` only
  when there is none (the user's own is never touched).
- `files.rs::write_indexes` (indexes → table → guides; the first failure is the note) takes `months_on_disk`
  (`MonthOnDisk{name, count, newest}`) so the table knows which months moved; when the months can't be listed, the root
  index, the table and the guides stay as they were (C# writes them from an empty list; checked through
  `write_indexes_with` — an unreadable folder can't be made as root).
- `run.rs::export_found` = `RunInTurnAsync` (checks `tests/export_found.rs` — the C# `Mass` scenarios against a Rust
  `MassServer`; parity table `export-found-notes` = `FoundNotes`, which C# took out of `RunInTurnAsync` for it,
  behaviour unchanged): list pages of `LIST_PAGE_SIZE` (200) with `get_task_list` (60 s, `Options.list_timeout`), page 1
  counted then `count=false` (a refused one → that page counted again: `counting_worked`), the sort fallback on page 1
  only (`fallback_worked`; HTTP ≥ 400 except 401/403/408/429), the next page asked while this one's cards are exported,
  list pages and card requests share one FIFO gate of 4 places; `TaskQuery::past_end`/`outside` guard a date filter the
  server ignored; `limit` 0 = all; a repeated page → `stuck`; a list shorter than promised → the second pass in another
  order (all: `DEFAULT_SORT`; with a limit: `CHANGED_ASC_SORT`; the first pass of «all» is `STABLE_SORT`) (`second_long`
  when it runs past `limit + 200`), its fresh tickets newest first, `overflow` beyond the limit; the summary =
  `summary(…, "По отбору")` + `found_notes`. `invalid_limit` (< 0) answers before anything starts. ponytail:
  «Остановить» waits for a list page already asked (ureq can't abort it; up to `list_timeout`, 60 s) — C# cancels it; as
  in 4.2, a request in flight finishes.
- Window (`src/app/finder.rs`, `src/search.rs`, checks `tests/finder_found.rs`, parity tables `export-found-label`,
  `export-found-confirm`, `export-found-tail` — C# `SearchViewModel.ExportFoundLabelOf`/`LimitOf`/`FoundTail` taken out
  for them): «Не больше, заявок» (`DEFAULT_LIMIT` 500; `limit_of` — ASCII digits only, else −1 → `invalid_limit`'s text;
  not a search condition: the list doesn't go stale; but part of the form, as C# `SearchFilter.Limit`: «Очистить» and
  the board's quick search set 500, the reopened window brings back the last person's search with its limit —
  `last_limit`, a non-number keeps the old), «Выгрузить найденные (N)» (`found_label`; «1 000+» stays a word, not a
  number), enabled when not busy, searched, not stale, total > 0, no question open (`can_export_found` =
  `CanExportFound`); ≥ `CONFIRM_FROM` (2000) to export (`export_count`; unknown total → the limit, 0 → all) → the
  question in the window (`asking`: «Выгрузить» and Enter / «Отмена» and Esc → «Выгрузка отменена.»; modal like
  `AskWindow`: the window's key handler swallows the other keys except Ctrl+A/C for its text, «Копировать» doesn't
  start, a new search drops the question); the board, the client and the folder are checked again on «Выгрузить»
  (`export_target`, shared with «Выгрузить выбранные»); the total is the one at the click; the summary's tail «Всего
  найдено N, взяты первые M…» when the limit cut it (`found_tail`); a client change drops the question.

## Layer 4.4: attachments downloaded into the knowledge base (`download_file`, `files.rs`, `Job::download`)

- Rules (`src/export.rs`, checks `tests/download.rs`, parity tables `settings-attachments`, `attachment-html`):
  `AttachmentScope` (Mine / All / None / `Other(n)` — a number .NET reads but no name has: downloads nothing),
  `downloads(scope, role)` = `Attachments.Downloads`, `is_html` = `IsHtml`; `Settings::knowledge_attachments` read like
  `AppSettings.Load` reads the enum (names any case and trimmed, numbers and numeric strings, names joined by commas
  OR-ed like flags: «Mine, All» → All; anything else → the file isn't read); `Context.attachments` defaults to None (as
  `ExportContext`), the window passes the setting (default Mine).
- Client (`Client::download_file`, checks `tests/download.rs`): `GET api/taskfile/{id}` streamed into a writer. The
  request runs on its own thread; the caller waits for the headers with one deadline for everything before them
  (`FILE_HEADERS_TIMEOUT` 60 s — C#'s one `CancelAfter`; ureq's resolve/connect/recv timeouts are only the thread's
  ceilings) and polls `stop()` every 100 ms. The body: a reader thread hands 80 KB chunks over a rendezvous channel, the
  caller waits per chunk (`FILE_IDLE_TIMEOUT` 60 s) polling `stop()` every 100 ms; ureq's `timeout_per_read` covers the
  headers too, so it is only the ceiling `max(headers, idle)`, and a silent server keeps that thread until it (ponytail);
  with equal limits the socket's timer fires first — `is_timeout` (ureq `Error::Timeout` inside an `io::Error` of kind
  Other) gives the same «сервер не ответил за … с: файл перестал приходить на N». Error bodies (refusals, pages) are read
  chunk by chunk too, at most `ERROR_BODY_BYTES` (exactly the limit is whole, one byte more is cut). Refusals through
  `head`/`refusal` (masked, logged once as «download_file HTTP {code}»), a page (`text/html`, any case, for a name that
  isn't html) through `evidence` («download_file html»). 300–303/307/308 with a `Location` that leads somewhere →
  the C# redirect error naming the path: `redirect_path` (`src/intraservice/redirect.rs`, parity table `redirect-path` —
  answered by a real HttpClient that follows a raw 302: trimmed, `?`/`#` dropped, `\` = `/`, dot segments removed,
  unreserved escapes decoded, a bad `%` → `%25`, valid UTF-8 escapes uppercased; a scheme without `//host` and an empty
  Location → not a redirect, just the code). Not followed (layer 1's `max_redirects(0)`): HttpClient follows **without
  the Authorization header** (the table's server saw none), so C# never gets the file through a redirect either; a
  same-path redirect is named here, C# follows it and ends on the server's 401 or login page (ponytail); C# throws
  `UriFormatException` out of the export on a Location like «https:/x» (open, C#), here it's the code. A write error of
  the writer → `Err`; `stop()` → `Err(Interrupted)`; the timeouts are tunable for checks (`with_file_timeouts`).
- Engine (`files.rs`, `run.rs`, checks `tests/export_attachments.rs` — `.SelfCheck.Files.cs` 1–10 and after on a Rust
  `FilesServer`; parity `export-files-note` (`files_note` — C# `FilesNote` taken out of `Job` for it),
  `export-progress-bytes`): `Job::begin` appends `LFS_RULE` to `.gitattributes` (`keep_large_in_lfs`, `append_once`) when
  the scope isn't None — failed → `lfs_note`, large files neither kept nor downloaded past `lfs_from`; per re-read ticket
  `downloads(scope, role_of(...))` → `save_files_with(…, list, download)` (seams `list` = C# `FileList`, the default keeps
  only files); `Job::download` = `DownloadAsync`: temp `{target}.{4 hex}.tmp` in `files/` (seam `Options.create_temp`: a
  disk error → «файл не записан: …», no retry), the job's retrying (network, 5xx), `>= Options.lfs_from` (`LARGE_FILE`,
  50 MB) → `files-lfs/` through `move_into_place` (busy → `WRITE_RETRY` pauses in 50 ms slices that hear the stop;
  seam `Options.move_file` = C# `MoveFile`), `written` (vanish check), counters (saved, bytes, large; bytes seen for the
  progress line «· вложения N»); stop or a trip right after the attachments → the ticket isn't written (no file, no
  temp; ponytail: `retrying` looks at the stop after a call too, C# only before the next one — a ticket read or
  downloaded in the very moment of a stop isn't written, the next export re-reads it);
  `files_in_base`/`ours_of` take the scope: an unchanged ticket is re-read when the setting now downloads its
  `files_missing` (its `my_role`) or files were deleted by hand. Summary: the LFS line, `files_note`, `volume_note`
  («Вложения в базе: files — …, files-lfs — …») whenever something was saved (no auto-export yet: C# only for the window).

## Layer 4.5: auto-export of closed tickets and the mirror (`src/export/closed.rs`, `src/export/pass.rs`, `src/autoexport.rs`)

- Rules (`src/export/closed.rs` = the pure part of `ClosedExport.cs`; checks `tests/autoexport_rules.rs` — the C#
  `ClosedExport.SelfCheck` asserts one to one, parity tables `autoexport-took`, `autoexport-of-ticket`,
  `autoexport-query`, `autoexport-page`, `settings-autoexport`): `ExportReach` (Mine / Closed / All / `Other(n)` — a
  number .NET reads but no name has, «Closed, All» OR-ed to 3: behaves as the mirror, its mark serves only «mine»),
  `ExportMark` (`covers`, `after` — never back, the minute's ids sorted), `Myself` (ids, else names via
  `rules::same_name`), `ExportScope` (`context` — the mirror downloads only mine, `current_for`, `takes_by_row`,
  `query` — **`changed.from` is the mark on the PC's clock** (`with_timezone(Local)`, C# `LocalDateTime`: a mark taken
  from a server date with an offset keeps that offset), `mine_by_row`/`mine_by_history`), `ExportFailures` (5 passes and
  an hour), `page_size`, `mark_serves`, `due` (`MIRROR_EVERY` 59 min), `took`, `of_ticket`, `before_mark`, `disorder`.
  Settings `auto_export_closed`, `auto_export_reach`, `auto_sync_minutes` read as .NET reads them.
- The pass (`src/export/pass.rs::run_pass` = `RunAsync`; checks `tests/autoexport_pass.rs` — `AutoExportCheck` 2–9г
  and `MirrorCheck` 1, 3, 4, 7 against its own fake server): one list page (`Client::get_tasks_page`, 500 + the mark
  minute's ids), order and dates first, current files cost nothing (`run::unchanged` — lazy, a month folder listed once),
  at most `BUDGET` (30) tickets with a request, history reads without retry (`run::read_lifetime`), known not-mine kept,
  the export by `export_rows` with `scope.context()` and `Options.listens: false` (no volume walk — C#'s null progress),
  the mark only past the rows done in a row; a `tickets/` folder that can't be made → the pass changes nothing (C#
  throws inside `InTurnAsync`).
- The engine (`run.rs`, `files.rs`; checks `tests/export_turn.rs` and additions to `export_rows.rs`,
  `export_found.rs`, `export_attachments.rs`): `ExportResult.current/errors/not_written/path_blocked` (only
  `export_rows` tracks, like C# `trackCurrent`), `waited`; **one writer turn per process** (`Turn::shared()`, C#
  `Writer`): `export_rows` and `export_found` wait for it («Жду: сейчас пишет другая выгрузка…», «Остановить» while
  waiting → «Остановлено, пока ждали…»); seam `Options.turn` — test helpers of files whose exports run in parallel take
  `Turn::private()`, production never sets it; `write_atomic` wraps a final move that failed after the temp was written
  as path-blocked (`is_path_blocked`); a failed attachment's full error is kept for the Landed text (`file_errors`, also
  «папка вложений не читается: …»); seam `Options.list_files` (an unreadable attachments folder).
- The app (`src/autoexport.rs` = `MainViewModel.AutoExport.cs`, window-free; checks `tests/autoexport_app.rs`, its one
  window test runs its sections under `catch_unwind`): **the mark lives in settings.json** since rust-0.15.0 — C#'s
  `AutoExportSince/Seen/Dir/MarkReach` (null reach = Mine), tied to `AutoSyncAccount` as in C#; the pass runs on a
  worker thread with a Settings clone and never writes settings.json: `keep_mark` keeps the new mark for
  `take_unsent()`, the window posts it (`Message::AutoExport { line, mark }`) and the UI thread puts it into
  `State.settings` and saves (`save_settings` — the one writer); the week-back start mark is written by the window
  before it spawns the pass (`AutoExport::start_mark`, C# saves it before any request); `App::finish` (main, after
  the event loop) delivers what the threads already posted, so a finished pass's mark isn't lost at exit; `AutoExport::new` ignores a mark of another folder
  (`same_folder`) or a reach it doesn't serve. The old `autoexport-rs.json` is read once at start (`read_mark`,
  `move_mark`: this account, same folder and reach, not over a settings.json mark of the same folder and reach with an
  equal or later `since`) and deleted; `can_run` = on, minutes > 0, a client, a writable board;
  `pass`/`pass_at(now, lapse)`: folder and `.gitignore` before any request, «who am I» once per run, statuses unless
  All, `run_pass`, the rest/not-mine/failures between passes, the given-up log lines, the state line («база знаний:
  HH:mm, …» — HH:mm at the pass's end, `now + lapse`) and «не удалось» logged once per distinct error. Window
  (`app.rs`, `main.rs`, `ui/board.slint`): a repeated `slint::Timer` — first after `FIRST_PASS` (15 s), then
  `next_pass_in(minutes)`; `App::auto_export_now()` runs the pass on a worker thread (`try_lock`: a tick while a pass
  runs does nothing; returns whether it started one); the line goes back through the `Message` queue into the tray's
  `tip` (`tray::tip`, with the inbox count: ≤ 127 UTF-16 units); quit sets the pass's stop flag. Not verified headless: the timer itself and the
  real tray tooltip on Windows.
- Deliberate differences: settings read once at start (no settings window, the apps never run together) — no
  «switched off mid-pass»; the board's own auto-sync (assignments, notifications) isn't ported — the timer runs only the
  export, with the auto-sync period and its «not 0» condition; inherited ceilings (C# the same): a download without a
  total deadline can hold a pass (and the turn) for hours; errors.log grows when the error text changes every pass; a
  ticket read or downloaded at the very moment of a stop isn't written (4.4).
