# The Rust prototype

`rust/` — see also `rust/README.md` (files, commands). The C# app is its oracle: a port keeps the C# behaviour rule by
rule.

## The Rust prototype (`rust/`, 2026-11-06; layer 1 — client and rules — `rust-0.2.0`; layer 2.1 — the board writes — `rust-0.3.0`; layer 2.2 — F5, import, the quiet read — `rust-0.4.0`; layer 3.1 — the toolbar and the board's search — `rust-0.5.0`; layer 3.2 — the search window — `rust-0.6.0`; layer 3.3 — its directories — `rust-0.7.0`; layer 4.1 — the agent text — `rust-0.8.0`; layer 4.2 — files of the knowledge base — `rust-0.9.0`; layer 4.3 — «Выгрузить найденные» and the table — `rust-0.10.0`; layer 4.4 — attachments downloaded — `rust-0.11.0`; layer 4.5 — auto-export and the mirror — `rust-0.12.0`; layer 5 — the board's auto-sync — `rust-0.13.0`; the search window's service filter and people by tickets — `rust-0.14.0`)

`rust/README.md` (files, commands). Layer 1: `src/intraservice/` (`parse.rs` = `.Parse.cs`, `html.rs` =
`HtmlToText`/`PageText`/`HtmlDecode` as hand-written scanners with .NET's regex semantics — keep them linear,
`errors.rs`, `charset.rs`, `query.rs` = `TaskQuery.ToUrl`, `mod.rs` = the client: `get`/`refusal`/`unparsed`, `Log`,
`my_open`), `src/rules.rs` (`AutoSyncRules`, `ClosedNames`), `src/link.rs` (`regex-lite`); a C# parsing change gets
its sample in `rust/tests/` too while both live. Data: `src/board.rs` (`tickets.json` in the C# format — every field
of `Ticket` in the order STJ writes them (`Notes` third: hand-written properties come before the generated ones —
checked against the real `TicketStore.Save`), unknown fields kept in `other` and written back, `Files: null` ≠ `[]`,
statuses read like `JsonStringEnumConverter` (any case, numbers), dates like STJ (`date` module), a
missing/repeated/non-Guid `Id` or note `Id` gets a new Guid (`new_guid`, from `RandomState`); rules copied from
`Ticket`/`Matches`/`ColumnViewModel`/`MainViewModel`: age, hidden «Готово», WIP, `MoveTo`, `Filter` +
`Ticket::matches` (3.1: `Matches` — words in title/description/number/url/notes, priority, old «Готово» hidden while
on; `visible`/`overloaded`/`hint` take it; in memory), `one_line` (titles), `Board` = owned tickets per column —
move/shift/insert/remove on top like `MoveTicket`/`Insert`, notes, `delete_question`; `load_tickets` decodes like
`File.ReadAllText` — BOM, U+FFFD), `src/store.rs` (`TicketStore`: `.tmp` + rename, a daily copy of the previous file
in `backups/`, 30 kept by name; `tickets_json` errs rather than write `[]`; `load_with` = `TicketStore.Load` of C#
0.26.1 since rust-0.15.0: a directory → «tickets.json — папка, а не файл: …»; 3 reads 200 ms apart (`READ_PAUSE`,
PermissionDenied not retried); JSON that isn't a board → `tickets.json.corrupt-yyyyMMdd-HHmmss` and an empty board;
`null` → empty, file kept; else «tickets.json не прочитан: …» — `tests/startup.rs`, `tests/store.rs`), `src/startup.rs`
(`prepare`: the mutex → the write probe `check_writable` (`.write-test`, C#'s text) → the store; `Stop::Quiet` = a
second start exits with no box, `Stop::Box(text)` = `fail` + exit before any window — as `App.OnStartup`; a store
failure is logged to errors.log first; `main` passes the tickets `prepare` read to `App::open_with` — one read),
`src/single.rs` (the mutex `Local\TicketBoard.SingleInstance`, shared with TicketBoard.exe — one app at a time). The
read-only board (`App::open(dir, false)`) is no longer opened by `main` (only by checks) and writes nothing, `src/journal.rs` (`errors.log` like `App.AppendLog`, only when the board is ours — the
client's `Log`, save failures, the panic hook), `src/capture.rs` (`QuickCaptureViewModel` state + `AddFromCapture`),
`src/sync.rs` (`Apply`/`ApplyCard`), `src/refresh.rs` (2.2: `ImportMine`/`NewCard`, `RefreshAll`'s rules — what to
re-read, `ClosedNames` with the directory's flags, the summary, `ClosedToMove` in board order, the move question,
«Оставить»/«Перенести»), `src/hotkey.rs` (`HotkeyService.TryParse` names), `src/clipboard.rs` (Win32 text),
`src/settings/mod.rs` (`settings.json` as C#'s `AppSettings` since rust-0.15.0: `load_settings` — C#'s `Load` rules and
texts: missing → defaults + a defaults file, 3 reads 200 ms apart, corrupt → `settings.json.corrupt-<ts>` + defaults
file, unreadable → defaults and the unread flag: the first `save` moves the old file to `settings.json.unread-<ts>`;
`read_settings` — the same reading, writes and moves nothing (the read-only board); `settings_json` writes all 25 C#
fields in `AppSettings`' order, enum names, nulls, STJ dates (`board::date`); `kept` holds what Rust doesn't interpret
(`LastSearch`, `StatusOnMove`, the write and Claude switches, unknown fields) and writes it back unchanged; the password
blob is written as read (deliberate: C# re-encrypted it and wiped an undecryptable one); duplicate keys — the last, as
STJ; comments and trailing commas — `strip_jsonc`; checks `tests/settings_write.rs` + table `settings-write`,
`tests/settings_readonly.rs`, `tests/settings.rs`; `src/settings/form.rs` — the settings form's rules as
`SettingsViewModel`: `Form`, `check` with C#'s texts (the pattern's parse error is regex-lite's, deliberately),
`http_warning`, `connection_input`, `apply` (C#'s trims, the password rule), `account_changed` (`ToLowerInvariant` per
char) — tables `settings-form-*`, `tests/settings_form.rs`), `src/dpapi.rs`
(CurrentUser, no entropy, base64). Network: `src/intraservice/mod.rs` (`GET api/task/{id}?include=status`, ureq 3 +
native-tls with the Windows store — `RootCerts::PlatformVerifier`, never the bundled roots; redirects not followed;
errors in the C# phrases, bodies through `redact` — secrets and any `Basic <token>`; `system_proxy` reads the WinINet
registry, direct connection). Window: `ui/board.slint` (Slint 1.18, Fluent, colours from `Tokens.*.xaml`; drag & drop =
`DragArea`/`DropArea` with in-memory `DataTransfer` user data — always an in-window drag), `src/app.rs` (models,
selection, edits through `App::edit` with a redraw `Scope` — one card row or the board, saves 600 ms later
(`SAVE_DELAY`) and on exit, the right panel (`PanelData`, `panel-status` bound both ways), the capture window, threads
answer through a `Message` queue drained by `deliver`, links only http(s) via `ShellExecuteW`; 2.2: import and F5 on
threads (F5 4 at a time, the directory alongside, results in board order) with busy flags, the dialog `Ask`/`Dialog` —
a window that arrives while another is open waits in `waiting`; the quiet read — `look_up` on one restartable
`lookup_timer` (400 ms, `PANEL_PAUSE`), `card_read` = `CardReadAt` in memory (`CARD_FRESH`, marked at the start of ⟳
and of the quiet read, put back if the read fails — `Mark`), the answer dropped if the client changed meanwhile),
`src/main.rs` (window, `SystemTrayIcon`, the settings hotkey → quick capture when the board is ours,
Ctrl+Alt+Shift+Space → the board when read-only, a message box on panic). **Read-only writes nothing** — checked in
`tests/ui.rs` (the folder byte for byte, an unreadable file too). Tests: `tests/*.rs` (`cargo test`; the window
through `MinimalSoftwareWindow` with a queue as the event loop; Windows-only parts run on CI).

**The window code by job (refactor round, 2026-12-05):** `src/app.rs` — `App`, `State`, `Message`, `wire`, `receive`
(dispatch only), board edits, `changed`/`changed_all` (redraw the given cards, then the panel, the state line and the
save timer once), `post(inbox, weak, message)` (the one way a worker hands an answer to the window) and
`move_by_hand(key, to)` — **the one path of a hand move** (arrows, «в колонку», drag), the hook layer 6's status
write will use; `Board::move_card` answers the column the card left (`Some(from)`), F5 and auto-sync call it directly
(not hand moves). `src/app/panel.rs` — the panel, the quiet read, ⟳ (`synced`, `quiet_read_answered`), the opener
(called with no borrow held). The ⟳ message is the selected card's only: written while that card is selected,
cleared when another is selected — every selection change (a click, a notification, a new card from capture or
search, a delete) goes through `App::select_key` (C# `OnSelectedTicketChanged`; before 0.14.1 one card's answer
overwrote another's «обновляю…», and a notification click brought an old answer back — `tests/sync_message.rs`,
`autosync_app.rs` 24а). `src/app/conversations.rs` — `Conversations`: the 2-minute cache and the page on screen
(`fresh`, `take`, `show`, `select`, `clear`, `newer_than`, `text_of`, `newest_shown`). `src/app/refresh.rs` — import,
F5, the connection check. `src/app/dialog.rs` — `Ask`/`Dialog`, accept/decline. The client (`src/intraservice/mod.rs`):
one `read<T>` behind every «get → parse → unparsed»; the building blocks of a write — `agent(timeout, pooled)` (a write
agent goes without a pool), `redirected` (HttpClient's rule: 300–303/307/308 with a Location; any other 3xx → «ошибка
сервера (HTTP N)»), `is_page`, `page`, `refusal(…, what)`; `uncounted_first` (count=false, on 400 again counted).

## Stage Р: the Rust app becomes the product (rounds А1 `rust-0.15.0`, А2 `rust-0.16.0`, Б1 `rust-0.17.0`, Б2 `rust-0.18.0`, В1 `rust-0.19.0`; 1.0 `v1.0.0` — the product: the exe is `TicketBoard.exe`, `rust.yml` makes `v*` tags full releases)

- А1 — its own files: `settings.json` read and written as C# (`settings/mod.rs`), the old `*-rs.json` state moved into
  it, `tickets.json` recovery and the startup order (`startup.rs`, `store.rs`) — see the paragraphs above.
- А2 — settings at run time. `settings/form.rs` — the form's rules (`Form`, `check`, `http_warning`,
  `connection_input`, `apply`, `account_changed`; tables `settings-form-*`). `app/settings.rs` + `SettingsWindow` in
  `ui/board.slint` — the window (C#'s labels and notes without «Запись в Интрасервис» and «Claude»; one instance,
  `App::show_settings` — toolbar «Настройки» and the tray; Esc/«Отмена» write nothing; «Сохранить»: errors → «Исправьте
  поля с ошибками», else `form::apply` → `Settings::save` → Err → «Не удалось сохранить: …» and nothing applied, Ok →
  `apply_settings` and close; «Проверить подключение» on a thread through the client maker, a stale answer — after
  an edit, a close or a new click (`settings_gen`) — is dropped; seam `use_protector` (DPAPI); `tests/settings_window.rs`).
  `app/apply.rs` — `App::apply_settings` in `App.ApplySettings`' order (client once — seam `use_client_maker`; «кто я»
  again; the parser; the account rule — «была моей», skip list, export mark, the search's lists and `LastSearch` ids;
  hints, ages, filters; the conversation re-read; the export state rebuilt; host callback `on_settings_applied` →
  main.rs re-arms the timer (15 s), re-registers the hotkey, the http warning); a pass in flight is dropped when its
  account/sync/export/folder no longer hold (`StillCurrent`/`StillExporting`); `tests/settings_apply.rs`.
  `tray.rs` — C#'s tray menu model (11 rows; import/F5 greyed only while each runs), the notifications' texts;
  `autostart.rs` — `HKCU\…\Run` value `TicketBoard` = `"<exe>" --minimized` (Windows registry; the value name is C#'s:
  one app at a time); `startup::minimized`; main.rs rebuilds the Slint tray menu every 500 ms (Slint 1.18 has no «menu
  opened»); `tests/tray.rs`. Windows-only, unverified here: the registry, the tray's native menu, the balloons, DPAPI.
  Rules learned in А2 (each pinned by a check): **the global hotkey's handler is set once** — global-hotkey 0.9 keeps it
  in a `OnceCell`, a second `set_event_handler` is silently ignored; `hotkey::Route` holds the current id. **The tray's
  checkable item binds `checked <=> root.autostart`** — Slint's menu sets `checked` itself on a click, which removes a
  one-way binding. **The password field is `PasswordBox`** (a `TextInput` without the context menu; the window swallows
  Ctrl+C/Ctrl+X and Russian С/Ч there) — Slint's `LineEdit` copies a password in clear text. **One `account_key`**
  (`settings/mod.rs`, char-by-char lowercase as .NET `ToLowerInvariant`; written to disk — skip list, export mark).
  **A result dialog shows the hidden board** (`show_dialog` → `show_board`; tray import/F5 don't show it themselves).
  **Every settings change that moves the export (account, folder, export off, sync 0) raises its stop flag**, and the
  pass checks it right after the status list (C#'s `StillExporting` after `GetStatusesAsync`); the answer is also
  dropped by `still_exporting`; a pass that ran on a state an apply replaced hands its mark to the new one (`ran`).
  The export pass counts as running until its answer is posted (`BusyGuard` after the post). Checks that wait for a
  pass wait for its effect (`auto_sync_running`, `auto_export_running`, a new pass starting), never for «the window's
  queue grew» — another job there lets the check run before the answer (it hid a mutant in round А2).
- Б1 — attachments in the panel and the card menu. `attachments.rs` — the name rules (`save_name`, `cache_path`,
  `runs`; tables `attach-*` answered by C#) and `files_folder` (`%TEMP%/TicketBoard/files/<FNV-1a of the address>/<ticket>`
  — not C#'s SHA-256: only the law «one server — one folder» is visible); `Client::file_size` (`Range: bytes=0-0`; 206/416
  → the Content-Range total, 200 → Content-Length; shares `open_file` with `download_file`). `app/attachments.rs` — the
  rows (key = ticket, file id, name; they live for the run), the size probe (one at a time, only for the selected card,
  after its pause or its own read; another selection drops a late answer — the row is asked again), «Открыть» (no API →
  text even for a cached file; cached → no request, re-marked if unmarked; download → temp → move, read-only; runnable by
  the original or the cached name or `AssocIsDangerous` → shown in its folder, never opened), «Сохранить…» (dialog first,
  then busy; copy from the cache or download to the target through a temp; read-only cleared; marked), retries as the
  export (500 once, else 2/5/15 s), progress only while busy; a read-only board refuses both. `shell.rs` — the Windows
  seam (`Shell`, `App::use_shell`): ShellExecute (its SE_ERR codes 26–32 get their own words), `explorer /select,"…"`,
  `AssocIsDangerous`, `GetSaveFileNameW` (no owner window — ponytail), the `:Zone.Identifier` stream. One selection path
  (`App::select_key`) restarts the probe only when the key changes. The card's `ContextMenuArea` sits between the
  `DragArea` and the `TouchArea`; the TouchArea's right press selects the card and calls `menu.show` (the press never
  reaches the menu itself). «Копировать ссылку» — the raw `url`, nothing when blank. Tests: `attachments.rs`,
  `download.rs` (probe), `panel_files.rs`, `panel_files_save.rs` (harness `tests/common/files.rs`), `card_menu.rs`.
  Windows-only, unverified here: the shell calls, the dialog, the mark, the menu's look and a real right click.
- Б2 — the panel's conversation and the knowledge base. `conversation.rs` — `to_rows` (C#'s `ToRows`: newest first,
  stable, undated last; the status chip only where it changed; table `conversation-rows`); the panel shows rows
  (`CommentData`), hides status-only ones behind the eye (state for the run, `State.show_all_events`), «⟳ Обновить
  переписку» reads the lifetime page now, bypassing the memory; C#'s messages. `export/ask.rs` — `request`/`cut`/`whole`
  (tables `ask-*`; `</ticket` neutralised ASCII-case-insensitively, as .NET OrdinalIgnoreCase), `file_in_base`
  (present / stale by `changed` to the second / missing / unknown when the base can't be listed; no `Created` → the
  whole `tickets/` tree). `app/ask.rs` — «В базу знаний» (pre-check `Turn::busy`, then `export_rows` with
  `queue: false, listens: false` → C#'s `BUSY` text at once; the folder at the click; the answer only to the selected
  card) and «Спросить базу знаний» (the card and the lifetime read once; the clipboard's sequence number taken at the
  click — moved → «скопировали другое»; works on a read-only board); the board's «кто я» cache (`State.me`), reset by
  `apply_settings`. Tests: `conversation.rs`, `ask.rs`, `panel_conversation.rs`, `panel_ask.rs`, `panel_export.rs`
  (harness `tests/common/base.rs`). Windows-only, unverified here: the real clipboard sequence number.
- В1 — the tray, the board's keys and empty states, quick capture and the search list. `tray.rs` — `tip(Badge, export)`
  (C#'s formula, > 127 UTF-16 units → 126 + «…») and `icon(px, taskbar_dark, window_dark, Badge)` → straight-alpha RGBA:
  the glyph from C#'s .ico frames (`ui/tray/{dark,light}-{16,32}.rgba`; the smallest frame ≥ px, else the largest,
  scaled bilinearly), the badge plate (h = round(12k), «9+» above 9, own 5×7 digits — `ponytail`), the overload dot with a
  transparent ring r + k. `App::tray_badge` counts ALL cards (search and filters don't touch the tray); `feed_tray` at the
  end of `refresh_in` feeds the badge and tip sinks; `main.rs` draws (`GetSystemMetrics(SM_CXSMICON)`, the registry's
  `SystemUsesLightTheme`) only on a change, the 500 ms tray-menu timer re-reads size and theme. Board: Ctrl+F/«а», Esc
  in any field leaves it and keeps the panel, Esc with nothing open deselects (`select("")`), Ctrl+N from fields;
  `board-empty` = no cards at all, `empty-hint` = no inbox cards while the board has some (C# counts visible ones —
  deliberate); row 3 of a card is C#'s DockPanel (↗ right, the rest clipped); «Проверить подключение» is only in the
  settings window. Quick capture: the hotkey toggles it (`toggle_capture_of`), fixed width 480. Search list:
  `list_key` (↓↑ Home End, Shift ranges, Ctrl+A keeps the picking order), the preview's 250 ms pause and the text cache
  (id + `changed`, 3 min, 60 entries; filled by the preview and «Копировать», emptied by `use_client`), the list scrolls
  (`content-height` = rows × a fixed `row-height` — titles elide; why it is a multiple of 4 — «Repaint in place» below).
  Tests: `tray.rs` (the .ico oracle copied to `tests/parity/`, a guard compares it with C#'s), `tray_board.rs`,
  `board_window.rs`, `capture.rs`, `finder_rows.rs`, `finder_copy.rs`; `common::window::wait_posted` waits for a
  number of posts from threads, not for «the queue grew». Windows-only, unverified here: the real tray, the theme and
  DPI size, the hotkey, scrolling and focus on a real window.
- 1.0.1 — the exe's icon (C#'s `<ApplicationIcon>`: Explorer, shortcuts, a pinned taskbar button read it from the exe's
  resources; the window and the tray set theirs at run time). `src/winres.rs::icon_res` turns `ui/app.ico` (a copy of
  `TicketBoard/Assets/app.ico`) into a `.res` as `rc.exe` makes it of `1 ICON "app.ico"`; `build.rs` includes the file by
  `#[path]`, writes `OUT_DIR/app.res` and passes it with `cargo:rustc-link-arg-bins` — MSVC only (the release; MinGW's
  ld takes no `.res`). `tests/winres.rs`: byte-equal to the golden `tests/golden/app.res` made by `llvm-rc`, the copy
  equal to C#'s; on Windows MSVC (CI) `ExtractIconExW` finds 1 icon in the built exe and 0 in the test's own exe (the
  control). No `embed-resource`/`winresource` crate: the format is 30 lines.
- 1.0.2 — a window restored from the taskbar is drawn whole (`src/app/repaint.rs`). `Epoch::bump` = `repaint-epoch` + 1
  (each window's background depends on it) — the next frame is whole; called when our code shows a window and by a winit
  event filter (`slint::winit_030`, feature `unstable-winit-030`; `redraw_after_restore` on all four windows in
  `App::open`) after every `Resized`. Why: winit 0.30 on Windows sends `Resized(0,0)` on minimize, the old size on
  restore, never `Occluded`; Slint 1.18.1 drops its buffer on size 0, but a change while minimized draws a whole frame
  into the minimized window (lost), and after the restore nothing is dirty — an empty frame, the window blank until
  hovered. `tests/shown_again.rs` — the tray path and the taskbar path for each window (`repaint::on_event` with winit
  events). On a Slint upgrade check `winit_030` still has `on_winit_window_event`.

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

## 1.2.0: the search window — «search like in mail» (`src/conditions.rs`, `src/app/finder*`, `ui/search.slint`)

New behaviour, no C# counterpart: the oracle is `docs/HISTORY.md` 2026-12-22. The sections «Layer 3.2» … «4.2» below still hold
for what the search asks and how it is exported; what changed on top:
- Files: `ui/search.slint` — the window (markup and keys only); `ui/common.slint` — `Theme`, `Badge`, `Kbd`, `Counter`, `Toggle`,
  the comment and attachment rows, shared with `ui/board.slint`. `src/conditions.rs` — pure rules: `chips`, `without`, `typed`
  (the line → the form), `number_of`, `ready` / `Ready`, `suggested_name`, `kind_of` (`tests/conditions.rs`).
  `src/app/finder.rs` — the window's state, search, preview, ticks, actions; `finder/line.rs` — typed conditions, chips, ready
  searches, sort; `finder/base.rs` — the «База знаний» column, the folder, the header line, «Спросить».
- **What is searched = `wanted_of`**, not the visible choice (`form_of`): a remembered or saved id the lists haven't shown yet (or
  don't have) stays a condition, its chip says «№N». By `form_of` a saved search clicked while the services were loading searched
  all services (`tests/finder_memory.rs`). Chips, ready searches, «условия изменены» and LastSearch compare the same.
- Typed conditions (`take_typed`): parsed at «Найти» only; go into the form, words stay; not understood → the message, no request,
  the list stays. `с:` / `по:` without a date are words. A number alone (`number_of`) → `get_task`, one row, shown; not a remembered
  search, `resolved` stays None, so «Всё найденное» is off (a default query would be «everything on the server»). 404/403 → the
  number as words. `"702180"` in quotes → words (`resolve` drops the quotes); a number left beside typed conditions gets the
  quotes itself, or the next «Найти» would open a ticket.
- **A search may wait** (`Finder::waiting`, `line::waits`): a condition by a list that is still loading (Enter on the board right
  after start) starts when the `References` answer comes (`resume`). A new search, clearing or editing the form cancels it
  (`stop_waiting`) — an emptied form would search every ticket on the server.
- **Focus**: an element that disappears with the focus leaves the window deaf, Esc included. Before anything goes (a panel, the
  preview, the question, an account change) the focus moves to the line or the list (`tests/finder_keys.rs`, real key events).
- **Ticks ≠ the shown row** (`Selection`, `selected`): a click and the arrows show; a tick, Space, Ctrl, Shift, Ctrl+A tick. Shift
  replaces only the range the previous Shift added (`span`). Actions: `Finder::acting` — the ticked in ticking order, else the shown.
- The list's order (`line::SORTS`) goes to the page requests only (`line::sorted`); `Resolved.query` keeps the default, because
  `export_found` with a limit takes the freshest by it.
- «База знаний» column: `places_in_base` (one listing per month folder, same answer as `file_in_base`) in a thread, by
  `base_generation`; reread after a page, an export, a folder change and an auto pass (`App::base_changed`). A row's `base`: 0 not
  known yet, 1 fresh, 2 stale, 3 none, 4 can't check.
- The preview is one read (`TextJob::page` → `Page`): the agent's text, description, comment rows, files; the cache holds pages.
  Attachments open and save through the panel's machinery (`attachments.rs`, by `RowKey`; `redraw_attachments` refreshes both).
- The folder is remembered when chosen (`choose_folder` → `remember_folder`): auto-sync writes there. An export still remembers its
  folder at `Started`, unless another was chosen meanwhile (`export_dir` empty).
- `SearchPresets` (`settings/mod.rs`): `[{Name, Filter}]` after `KnowledgeGitPush`, written when not empty; a broken element is
  skipped. An account change zeroes the ids in them.
- Slint: `narrow` is set by `changed width`, not bound (a binding on the window's width that changes a width inside is a binding
  loop); `FlexboxLayout` wraps the ready searches; `tests/repaint.rs` ignores
  differences up to 8 of 255 (a rounded corner cut by the redraw border). The table's rows go to the panel's very edge for the same
  reason. Geometry in a headless check: dispatch a mouse move first, `if` elements appear in the layout only then.
- Checks: `tests/finder_line.rs`, `finder_ticks.rs`, `finder_base.rs`, `finder_preview.rs`, `finder_keys.rs` (new) and the older `finder*.rs`. Pictures:
  `cargo run --example shot -- <dir>` (`search*.png`). Not verified here: rendering, focus and the folder dialog on Windows.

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

## 1.4.0: quick search over the board, Ctrl+K (`src/app/palette.rs`, `ui/palette.slint`)

A layer in the board's window (as the question is), not a window. Decisions: `docs/HISTORY.md` 2026-12-23 1.4.0.
- `Palette` — the state (the line, the matching cards, what the server found, the selection), pure of windows; `Desk` — everything around it
  (windows, state, queues), one method per thing a person or a thread does; the window's callbacks hold a copy. **Timers hold only a weak
  window and call its callback** (`palette-search`, `palette-read`) — a strong state there would be a cycle.
- **Nothing of its own about searching**: the line — `conditions::{typed, words, complete}`, the request — `finder::Query` (the search window
  runs the same), the preview — `finder::TextJob` and the search window's cache, the knowledge base — `ask::Job` (the panel's commands).
- The selection is the ticket (`Pick`), not a row number: it survives the answer, the base marks and a ticket turning into a card
  (`Ctrl+B`). Rows found by the former line stay pale and are never selected by themselves — `Enter` would open the wrong ticket.
- A late answer: `generation` (the line), `base_generation`, `page_generation`. `palette-refresh` — «the board, the base or the lists
  changed»; a closed layer ignores it and catches up when opened. No answer last time (an error, no API, another account) — opening asks again.
- `select_key` closes the layer: whoever selects a card wants it seen. A question over the layer takes the focus, the line takes it back.
- Lines in the layer keep a whole screen pixel off their neighbours and the layer stands on whole pixels (`Divider`, `whole`):
  `tests/repaint_palette.rs` at 110–175 %. A scroll bar grows for 150 ms after it appears — the check waits it out.
- Checks: `tests/palette.rs` (opening, list, selection), `tests/palette_actions.rs` (actions, preview, sizes), `tests/conditions.rs` and
  `tests/board.rs` (last ones). Pictures: `palette-*.png`.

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

## 1.6.0: «Похожие решённые» in the panel (`src/similar.rs`, `src/words.rs`, `src/export/read.rs`, `src/app/similar.rs`)

- **Everything comes from the base's own files**: `tickets.csv` (`table::read` — by column names, `None` = no table of ours) and the ticket files
  (`export::read` — `text` refuses a path out of the base; `description`, `comments`, `plain` = `export::escape` undone). No server, no model, no index
  and no cache: one table read and at most 90 small files per question, in a thread (20 000 tickets — 0.45 s in release).
- **Rules** (`similar.rs`; the numbers and why — `docs/HISTORY.md` 1.6.0): words without endings (`words.rs`: Snowball Russian, held by
  `tests/golden/stems.tsv` — answers of the reference stemmer), IDF over the solved tickets, two passes (table, then descriptions of the best 60),
  thresholds 0.3 of the title's weight and 0.4 of the best. A word only the question's description has is judged by 30 tickets spread over the base
  (`SPREAD`): the table knows nothing about descriptions, and «кабинет» would count as the rarest word. A title word no solved ticket has: a number
  isn't counted, another word counts as the average of the known ones — a surname or an inventory number must not hide the match. Same titles
  are one line showing a member that scores as the best one (`AS_GOOD`). Solved = `ClosedStatusNames` or `Row::ended` (a closing date or answer). **Change a number only with the sample**: `tests/similar/*.tsv` — every
  question's first answer is right, a question about nothing gets nothing. The sample is made up; real tickets may ask for other numbers.
- **When** (`App::show_similar`, called with every showing of the panel): the question (`Asked`: card, its words, the folder, closed statuses, open
  tickets, `base`) differs from the last one → a pause (`PANEL_PAUSE`), a thread, `Message::Similar`. A late answer is dropped by `generation` (search) and
  `page` (the opened ticket's comments). Another card or folder drops the rows at once; the same card keeps them until the new answer. Files of the base
  changed → `App::similar_again` (a pass, an export, a folder picked in the search window). One reading at a time (`reading`): a dead network drive
  doesn't pile up threads. No base last time → choosing the card or opening the panel asks again (`ask_anew`); a base that couldn't be read
  (`unread`: the folder is gone or the table is there but unreadable) leaves the shown rows alone.
- `CommentRow` (board.slint) is one record of correspondence: the panel's and the opened ticket's. The answer isn't repeated among the comments, and an opened
  row shows it whole from the file: the table keeps 300 characters of it (`said_in`).
- `SimilarRow.text-width` comes from the scroll area as a number: with a width from the layout the height of wrapped lines didn't reach the panel's
  scroll range and its end couldn't be reached.
- Checks: `tests/words.rs`, `similar.rs`, `export_back.rs` (rules), `similar_window.rs`, `similar_layout.rs`, `repaint_similar.rs`.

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

## 1.8.0: the knowledge base in Ctrl+K (`src/export/index.rs`, `src/app/palette/base.rs`)

- **The index** `base-index.tsv` (next to `tickets.json`, not in the base): the first line — which folder and `VERSION`, then a line per ticket file in the order of
  paths (path, `time:size`, id, date, status, title, url, words), the last one — how many. Any doubt (another folder, another version, no last line) = no
  index, it is built again. **Change what a line holds or how words are made → raise `VERSION`.** A file that isn't ours has a line with id 0: it isn't read again.
  One that failed to read (the share blinked, an antivirus holds it) has no line at all: it is read the next time. Two files of one ticket (a git
  merge) are one ticket in `find`, the later path speaks for it even when only the earlier one matches. A `.tmp` left by a program closed mid-build is swept after ten minutes.
- `refresh` — a walk of `tickets/*`, then the old index and the walk merged as two sorted lists into a new file (`disk::write_atomic_with`): only files with another
  time or size are read, four at once, 200 a batch. `find` — one pass over the file, `None` = there is no index yet. Neither keeps the base in memory:
  20 000 tickets of ~220 words are 64 MB on disk and 11 MB of the process; the first build 5 s here (a loaded machine), a re-check 0.2 s, a search 0.12–0.21 s.
- **Words**: `words::beginnings` is what a ticket is found by the beginning of — each word as written (every beginning of it works: a half-typed «доступнос» is longer
  than the stem; «hp» finds «HP1020»), its stem when it isn't the written word's own beginning, and codes: addresses, versions, inventory numbers whole, because
  `words` drops their short pieces. The line is cut by `words::tokens` («srv-01,принтер» — two), all are required; a word matches by its stem or as typed. A typed code must be found whole; one with letters («hp-1020») may be found by its pieces.
  A path gives its beginning (64 signs) and every code inside it; a typed path is found whole or by all its names («srv-01\обмен»).
- **The group** (`Base::rows`): `wanted` — the line is long enough, `found` — the last answer, `stale` — it is of the former line (pale, never chosen by itself: `Enter` would
  open another ticket). `line_changed` runs before `arrange`, or the old group outlives its line. `none` — no `tickets` folder. Three rows beside a live server, thirty without one or after «ещё N». Dedup: cards → base → server; `above` in `arrange` grows as it goes.
- **When**: the layer opens or `palette-refresh` comes (a pass, an export, another folder) → `refresh_index`; one at a time, asked again meanwhile → once more (`again`). It
  changed something → the same line is looked up again. A read-only board only looks, never writes. Another folder → `stop` ends the former one's reading. An
  unreachable folder (`ask::listable`) is `Failed`, not `NoBase`: the index goes on answering, the preview says «папка базы знаний недоступна».
  «читаю впервые» only after `find` has said there is no index (`first`).
- **The preview** is the ticket's file (`FilePage`), the whole correspondence in `PaletteData.talk`, newest first; no request. A new answer for the same line reads the
  chosen file again in place (`about` stays, so does the scroll). A row that moves between the base and the others (Ctrl+B, an export) starts its preview
  over: one comes from a file, the other from the server. `Enter` without a client or with a silent server (`no_server`) opens the file (`Shell::open`);
  `Ctrl+B` needs a client. A double click opens only when both clicks hit one row (`clicked`): the first one on «ещё N» moves the list.
- Checks: `tests/base_index.rs` (rules), `palette_base.rs` (the group), `palette_base_layout.rs` (look, repaint); the kit `tests/common/index_kit.rs`.

## 1.9.0: what the agent wrote, on the card (`src/pages.rs`, `src/app/pages.rs`, `src/export/solution.rs`)

- **The agent works on its side** — in the base's git repository; the program calls no model and only reads the files: `answers/<id>.md` (the ticket's answer) and the
  articles — pages under `Knowledge Base` with `ключевые_слова:` in their properties, names on `_` and `.` skipped. The folder's name is a constant: one base.
- **Text** (`pages::page`): the first `# ` is the title (none — the file's name), `## ` starts a section, the text before it is the lead. `line` / `inline` / `links` / `marks` undo what
  Obsidian draws; code between backticks and in fences stays as written, `\\srv\share` keeps both strokes. A table is a line per row, a picture is «(картинка)».
- **Which articles** (`pages::fitting`; the numbers were measured on the real base — `docs/HISTORY.md` 1.9.0): the question's words as in `similar.rs`; a word in the file's name, title,
  keywords, stage, lead or headings counts 1, elsewhere 0.5, a word of the question's description ×0.35; rarity by 60 tickets spread over the table (as if there were
  always 60, so the threshold doesn't depend on the base's size). Among the tickets an article cites none of the same service → ×0.7: this alone took wrong
  articles from 27 % to 4 %. Threshold: 10 points and 0.4 of the question's weight. An article that names the ticket is first, without a threshold.
- **The section** is asked by the thread of «Похожие решённые» (`look_for_similar`: one table read for both; `Answer::Found.pages`, `Fresh`), so the pause, the generation and «one
  reading at a time» are shared. No folder → nothing changes; a table that is there but unreadable (being rewritten, re-saved by Excel) → the answer is taken, the articles stay as they
  were; an answer file that is there but unreadable → the shown one stays and is asked again. `Pages::take` tells that the open page will be drawn anew (changed, gone, moved up): the
  focus of a text in it goes with it → the board gets the keys, if the last text one read was in a row of the base (`Reading.from-base`, not the present focus: an inactive window has none).
- **The answer comes by git while the card is open**: every 20 s (`use_answer_watch` in checks) a thread looks at the file's time and size (`Answer::Stamped`); another one → the
  question is asked again. Not while the base is being read (`settled`): a slow disk would be asked again before it answers, for ever. Not with the panel closed.
- **Slint 1.18.1**: a row changed in a model that is itself bound through a condition or a struct field changed in the same tick stays old on the screen (`repeater.rs`, `row_changed`: the
  instance is marked, the repeater isn't). So `page-sections` and `similar-comments` are bound without `self.mine ? … : []`.
- **`solution`** in `tickets.csv` (`export/solution.rs`): the closing reply if it says anything after questions, requests and stock words are taken out; otherwise the last public reply before
  it that does (two words at least; not the initiator's, not the robot's `IntraService`, not «… согласовал заявку»). Computed from the ticket's file while the table is built
  (`table::solved`), not a property: the files keep their format. `table::read` gives it as `Row.solution`, falling back to `closing_comment`. C# has no such column: checks drop it before comparing.
- `SCHEMA.md` tells the agent what the card shows: `answers/<номер>.md` and the articles (`table::schema`, two lines C# has not).
- `base-index.tsv*` goes into the `.gitignore` of the program's folder when that is in a repository (`files::ignore_in_git`, before the index is written).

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
- Tests that open a card: a reading pause of zero makes the panel read twice (the choice and the panel's opening) — use `READING` as `silent_board.rs` does.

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

## 1.14.0: an answer to Intraservice from the card (`src/reply.rs`, `src/app/reply.rs`, `src/intraservice/write.rs`, `ui/reply.slint`)

- **One place writes.** `App::put_reply` → `Client::change_task`, called only by `reply_checked`, only from the stage `Checking`. `tests/write.rs` reads the sources: `.change_task(` lives in `app/reply.rs` alone, a non-`GET` request in
  `write.rs` alone. The fakes of `tests/common` answer 405 to any write a check has not allowed (`common::writes`) and fail it. A new write is the user's decision, then these two checks.
- **The request**: one `PUT api/task/{id}` with only what changes (`StatusId`, `Comment` + `IsPrivateComment`, `Changed` as the server sent it). Its own agent and connection, no pool, no redirect, no retry, 30 s. `Connected`, the last link of ureq's
  connector chain, tells «not sent» (Refused) from «unknown»: the kind of the error does not. An answer that echoes the comment or the password is neither shown nor logged.
- **The stages** (`Stage`): Reading → Ready → Checking → Sending → (Lost). The button starts `Checking`: the card, then the conversation, are read again — in this order: the other way round a record written in between would be accepted unseen. `reply::news` against what
  was on the screen: anything new → nothing is sent, it is shown and marked; the button and Ctrl+Enter are deaf for 0.7 s then (`unread` in `ui/reply.slint`): the second click of a double click is not «read and pressed again». What goes is what is in the form when the check ends.
- **Lost** — no answer: the ticket is re-read; the words found in it that were not there before (`arrived`) → sent; not found → said, the draft stays, the user decides. Never repeated by the program.
- **A form belongs to its ticket**, not to the selection. Closed with a PUT on its way, it lives on and tells the outcome (the panel's line or a dialog); reopened — the same locked form. Drafts: per number, in memory, forgotten with the account. «Только сотрудники» is not remembered.
  `finish_replies` waits 10 s for a PUT on its way; the rest goes to errors.log — number and reason, never the words.
- **A hand move** (`offer_status` from `move_by_hand` and `on_drop_card` only) opens the form with the column's status when `AllowStatusWrite` is on; `StatusOnMove` of C# wins over the default rule. Nothing to offer → it closes by itself. After such a sending the card stays where it was put.
- Slint traps: the std ComboBox changes under the wheel and picks the first item of a new model — the list «другой…» is ours; Tab selects the whole field, so the next letter would erase the answer; texts in a ScrollView need an explicit width.

## 1.15.0: files of a note, letters (`src/export/notes.rs`, `src/mail.rs`, `src/export/texts_queue.rs`, `src/clipboard.rs`, `src/app/attach_note.rs`)

- **A file is a note's** (`Note.files`, JSON `Files` after `Text`, written only when there are any): names only, a name that is not one plain name is dropped on reading — the board may come by git. It lies in `files/<month>/<ticket>/` as
  «заметка 2026-12-29 14-05-12.png» or «заметка … — письмо.msg» (`OWN_STAMP`, `is_own`). No number in front: `prune_files` and `attachment_id` take a leading number for the server's file.
- **`notes::store`** never replaces: a temporary, then the free name is claimed with `create_new`, then the rename. Over 50 MB, a folder, no base → words. **`drop_files`** removes only names with our exact stamp that no other note of the board names.
- **In the ticket's file** (`Noted::in_file`): under the words, after an empty line (else a table or a quote would swallow the link), a line per file — the attachments' own link (`files::link`); a missing one is «<name> — файла нет», and the card isn't remembered as
  checked, so the link appears with the file. `Noted::told` — what `OPEN.md` says: the words, else the names. The month is that of the ticket's creation, from the properties of its file.
- **Letters** (`mail::words`): MS-CFB + MS-OXMSG and RFC 5322/2045/2047/2231 by hand, no crates. The bytes come from strangers: every read is bounded, a chain is no longer than the file, nesting ≤ 16, no allocation trusts a size from the file; invisible signs go away (they
  would split «пароль» and pass the mask). `texts_queue` reads them without the recogniser, also when it is broken. **`FOR_LETTERS`**: a texts file over `read::LIMIT` (4 MB) is not read at all, so letters that don't fit are marked unread instead.
  Real data (2026-12-29): 31 letters of 31 read in 0.8 s, none of 489 texts files lost or changed a section.

## 1.16.0: asking the marking system from the card (`src/marking.rs`, `src/app/marking.rs`, `src/app/settings.rs`)

- **Rules without the window — `src/marking.rs`.** `numbers(text)`: an order «letters+digits-KIND-year» (Latin look-alikes become Cyrillic) or `WMS`+8–12 digits; a package `00`+20 digits+2–3 signs; a code `01`+GTIN with a right check digit+`21`+a serial of **20 signs, rarely 13** (3 247 of 3 259
  real codes have 20; the rule of 13 would have said «нет» about every one). Digits of zeros only are a sample («проверьте номер (АБ000000-…)» in the server's own refusal, which becomes a note), not a number.
- **`answer(bytes)`** takes a tree of any shape, no deeper than 64: it looks for the known fields wherever they stand, codes come in base64. No data → the server's words, 300 signs at most, the password masked before they are cut. **`summary`** — the lines of the panel and of the note:
  a code of the ticket is «есть» (whole, or 13 signs of the serial when the ticket has no more), «похожий есть, сверьте» (the beginning alone), «нет». Never a false «нет».
- **`Client`**: one `POST`, Basic in UTF-8, no pool, no redirect, no retry, 90 s, 32 MB. 4xx with words is an answer («нет такого»), 401/403 and a page are errors. `check()` — the same request without numbers. `tests/marking.rs` pins the body byte for byte and, by reading the sources, the one place that sends.
- **The section — `src/app/marking.rs`.** `numbers_of` — title, description, notes, the read conversation, counted anew by every `show_panel`. One question in the whole program (`Marking.running`); 0.7 s after an answer the buttons are still off (`REST`: the second half of a double click). The answer goes to
  the card it was asked from, under its number's row (`answers`, in memory till the exit), and into a note when it is a new text; the card is gone → dropped; address, login, password or the mode changed → `settings_changed` forgets the question at once, the late answer finds no owner.
  Rows are updated in place (`put`): a replaced model would lose the focus and the window the keys.
- **Packages** beyond five are «и ещё N», shown by «Показать все»; one with an answer is always shown. Without an order «найдутся в ответе о заказе» is not promised: 140 of the base's 206 tickets with packages name no order.
- **Settings**: `MarkingUrl`, `MarkingLogin`, `MarkingPasswordProtected` after the other own fields, written only when set. The stored password goes only to the server it was typed for: another scheme, host or port → «введите пароль ещё раз»; an emptied address forgets it (else it would leak through the empty
  one). The section is hidden with «Работать с Интрасервисом» off — then its fields are neither checked nor saved.
- Seams of the checks: `App::use_marking`; `tests/common/marking_server.rs` counts connections and requests; `marking_kit.rs` — the board around it.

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
- **Slint traps**: a `DropArea` whose `can-drop` refuses still gets the drop — disable it; a text that depends on the window's width is a binding loop — count it in `fit()`; `Segment`/`SmallButton` widths are rounded to device pixels, or a partial repaint loses a border at 125 %.

## 1.18.0: the user's own phrases in the reply form (`src/reply.rs`, `src/app/reply.rs`, `ui/reply.slint`)

- `ReplyPhrases` in `settings.json` (`Settings::phrases()`): none in the file → the usual six (`reply::usual`), an empty list → no row; a list equal to the usual isn't written, so a better usual one reaches everybody who hasn't changed it.
- The settings field is a view of the list: `lines` out, `phrases` in; an untouched field leaves the list of the file alone. A name — up to the first colon within 24 characters, else the beginning of the words.
- A press (`press_phrase`) changes the text by the path of typing (`edit_reply`): the draft, the button's words and the lock follow. `greeting`: the last public author who isn't the user, else the requester; before the first pass the user's name is unknown — nobody is named. `spoke_today` is shared with «Напомнить», whose phrase is the one of that name.

## 1.19.0: a crash is an answer, one clock, the shape of the code (`src/crash.rs`, `src/app/work.rs`, `src/clock.rs`, `tests/architecture.rs`)

- **A crash in the background** (`app/work.rs`): the release unwinds. Every thread of the window starts through `work(job, body, fell)`: the body sends its answers as always, a panic calls `fell(CRASHED)`, which sends the answer that ends the job — the section's words of a failed request with «сбой программы — подробности в errors.log» in place of the reason.
  An answer of `fell` must be harmless when the job has already ended: the window checks it against the state of the section (generation, stage, «busy»). A new job: a variant of `Job` with a name, a scenario in the file `suite_of` names (`tests/common/work_kit.rs`, no `_` there — it won't compile without one).
  **Sending a reply is the exception by meaning**: a crash of `ReplySend` is an unknown outcome — said, the ticket is read again, never repeated, never «не отправлено».
- **The panic hook** (`crash::install`): the window's thread — journal, box, `abort` (its state may be half changed); any other thread — one line «Сбой в фоне (<работа>): файл:строка: слова». `crash::words` keeps the first line up to the first quote: Rust quotes the data there (ticket text, server text).
- **One clock** (`src/clock.rs`): `now()` for days, `instant()` for pauses and ages. A check moves it (`set`, `advance`), the program never. Window checks stand on one day (`common/window.rs::stand_on_day`, 2027-03-17), `TB_DAY=2028-02-29 cargo test …` puts them on another; the gate repeats those that draw days on three more.
  A file the program compares by its time gets that time from the kit (`write_that_day`). `std::time::Instant` left: only where a check measures itself.
- **The shape of the code** (`tests/architecture.rs`): what may use the window, the clock, threads; sizes of functions (100 lines) and files (1000) with a list of those that are longer and may only shrink; the fields of `State`; dropped errors explained; the release's text for the version. Red → split the thing or move it, don't raise the number.
- **Lints**: `#![warn(…)]` at the top of `src/lib.rs` and `src/main.rs` (the gate runs clippy with `-D warnings`), not in `Cargo.toml`: there they would also hold for the checks, where `unwrap` is the check.
- **Random broken data** (`tests/broken_input.rs`): 26 groups of parsers, 8 seconds, the same data every time; `BROKEN_SECS=600 BROKEN_SEED=7` — a longer look elsewhere.
- **CI** (`rust.yml`): `deps` (`cargo deny`, also weekly), two halves of the checks (`tools/shard.py`), the exe — at the same time; only the job `release` may write. A new advisory turns `deps` red without a change of ours: update the package, or accept it in `rust/deny.toml` with a reason.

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

## Layer 3.2: the search window (`src/search.rs`, `src/app/finder.rs`, `SearchWindow` in `ui/board.slint`)

Rules without the window — `src/search.rs` (checks: `tests/search.rs`, `tests/query.rs`, the parity tables
`search-dates` and `search-rows`):
- `parse_span(from, to, label)` = `TicketSearch.ParseSpan`/`TryDate`: the two date fields into a `DateSpan` (from the
  start of the first day to the start of the day after the last) or the error text. The notations are read by a small
  scanner with .NET's exact-parsing rules, not by chrono's `parse_from_str` (more lenient): `D.M.YYYY` (day and month
  1–2 digits), `DD.MM.YY` (00–49 → 20xx; .NET makes 50–99 19xx, which the 2000–2100 rule refuses), `YYYY-MM-DD`; ASCII
  digits only.
- `SearchFilter` (the form; `usual()` = «мои закрытые», the window's start; `quick(words)` = Enter on the board),
  `resolve(client, filter, statuses, closed)` = `TicketSearch.ResolveAsync` without service, type, saved filter and
  «one status» (step 3.3): the C# order of checks and requests, no ticket request before an error, the notes over the
  list. `Client::find_users` = `FindUsersAsync` (one page of max + 1), `Client::find_tasks` = the window's page (50,
  `include=status,service`, «ничего не найдено»), `TaskQuery::outside`/`outside_words` = the guard for a filter the
  server silently ignored.
- `Results` = `LoadPageAsync`: pages glued without repeats, total ≥ shown, «ещё» while a non-empty page leaves some
  unshown and fewer than 1000 are shown, the texts above the list (thousands with U+00A0, «1 000+»), the warning about
  rows outside the conditions; `service_of`/`details_of` = `FoundTicketViewModel`'s labels.

The window — `SearchWindow` in `ui/board.slint` (form on the left; the list, the texts above it and the preview on the
right) and `src/app/finder.rs` (a child module of `app`: it sees `State`). Opened by the toolbar button «Поиск заявок»
and the tray item (`open-search`: the window as it was; after a quick search, the conditions from before it — `usual`,
as `_quickMode`) and by Enter in the board's search box (`server-search`: `SearchFilter::quick`, search at once). It
starts from settings.json's `LastSearch` (since rust-0.16.0, C#'s `SearchFilter` shape — `search.rs` serde: member
order, `Status` written as a name, read as a name or a number in C#'s order Any 0, Closed 1, Open 2, One 3; nothing
stored → mine + Closed + 500; tables `search-last-read`, `search-last-write`, `tests/finder_memory.rs`): restored at
start and on the quick-search reopening, saved after a user search whose resolve succeeded (not the board's Enter;
«Сбросить» doesn't save); `Finder.wanted` keeps stored ids while the lists aren't loaded; an account change zeroes
the ids (`search::forget_account_ids`, from `apply_settings`). The export folder (`KnowledgeDir`) is remembered when
an export gets its writer turn (`export::run::Options.started`), with C#'s notes; «Выбрать…» — `IFileOpenDialog`
(`FOS_PICKFOLDERS`, Windows), seam `App::use_folder_picker`.
Threads post `finder::Found` into the window's own inbox, drained by its `deliver`; an answer whose `generation`
(`preview_generation`) isn't current is dropped — a new search, «Показать ещё» and `use_client` (`forget_found`) start a
new one. The directories are read on the window's first show (layer 3.3, below). Preview = description +
`conversation_text` of the first lifetime page (the panel's renderer; the agent's Markdown comes with the export layer).
«+ На доску» = `AddKnown`: number, link, title, priority Mid → top of «Входящие», selected, ⟳ (`sync_card`); already on
the board — nothing; read-only — `ADD_READ_ONLY` above the list. Checked by `tests/finder.rs` (one test: the platform is
set once per process; the headless harness is shared with `tests/ui.rs` through `tests/common/window.rs`).

## Layer 3.3: the search window's directories (service, type, saved filter, one status)

Client — `src/intraservice/mod.rs` (checks: `tests/directories.rs`, the unit tests at the end of the file):
- `get_services` = `GetServicesAsync`: the full directory (pages of 1000, at most 5); refused or empty → the services I am
  assigned to (`for=filtertasks`); none → the services of the latest 1000 tickets (`get_task_services`: one page,
  `count=false`, on 400 again with the count; by name, no repeats; its own 30 s limit, and the timeout text names it).
  A failure that passes by itself, or 401, is an error without fallbacks; 500 is a refusal (the fallbacks go). Result
  `Services {items, error, note}`: the note says which list it is or why it is empty — the C# texts.
- `get_task_types` (with archived), `get_saved_filters` (`resource=task`, one page).

Rules — `src/search.rs` (parity tables `search-service-children`, `search-service-labels`): `service_with_children`
(by `Path`: «4|40» without a trailing bar is nested too), `service_label`, `type_label` («(архив) …»), `filter_label`
(«… (по умолчанию)»), `children_note`; `resolve` takes the service list and builds service/type/saved filter/«one
status» (`filterid` + `ROW_FIELDS`).

Window — `src/app/finder.rs`, `ui/board.slint` (checks: `tests/finder_lists.rs`, one `#[test]` with a `catch_unwind`
per scenario):
- The directories are read on the window's first show, all four at once (`read_references`: a thread per directory,
  joined — one `Found::References`); only the unread ones are asked again on the next show; while a read runs, another
  show asks nothing. An empty status list isn't kept (asked again); an empty service list is an answer.
- Lists (`show_choices` = `FillChoices`): status «Любой», «Закрытые», «Открытые», then each server status; a partial
  service list without indents. Choices travel by number: `form_of` reads the indexes through the `Finder` lists,
  `set_form` = `SelectWanted` (not in the list, or 0 → the first row). After a directory answer the form is put back.
- Failures: «Не загрузились: статусы (…), типы (…). Поиск работает и без них.» above the conditions, in the C# order (the
  order the answer is handled in); under the service field — what the list is or why it is empty.
- A search reads the statuses itself when it needs them and they aren't there (it doesn't wait for the window's read —
  unlike C#, which awaits the running read; the price is a second `/api/taskstatus` when both run) and fills the list;
  a late failure of the window's read then changes nothing. The quick search from the board doesn't wait either.
- `use_client` (`forget_found`) drops the lists, the failures and the notes, ignores the old client's answers
  (`references_generation`) and drops the numbers of the remembered conditions (service, type, filter; one status →
  «Любой»), keeping «Закрытые»/«Открытые» — as C# `ApplySettings`.
- Mutants: `tools/mutants.py` runs `cargo test --lib` too (the `#[cfg(test)]` modules inside `src`) for `src/app.rs`
  and `src/intraservice/mod.rs`.

## The search window, 0.14.0: a service by part of its name, a person without the user directory

The port of TicketBoard.exe 0.26.0 (`docs/map/search.md` § 0.26.0 — the rules). `src/search.rs`: `filter_services`
(`FilterServices`; `fold_yo` + `rules::fold`), `name_matches`, `people_of`, `find_people` → `find_people_in_tasks` on
HTTP 401/403/500 with the `rest` query built in `resolve` before any person lookup; `Client::get_task_people`
(`GetTaskPeopleAsync`: like `get_task_services`, `fields=` only without a saved filter). Window (`src/app/finder.rs`,
`ui/board.slint`): a LineEdit `service-search` (it doesn't call `edited()`; `service-search-edited`) over the service
ComboBox; `Finder::shown_services` — the rows after «— любой —», the index of the window's list maps through it
(`form_of`, `set_form`); `show_services(text, chosen)` keeps the chosen service right after «— любой —»;
`apply_form` (the quick search's form and the restore of `last`) rebuilds the list keeping the restored service, as
C# `_wanted` → `FillChoices`; typing never chooses (a hidden chosen row is labelled flat); a new service list applies
the text; «Очистить» empties it. Names: an initial never stands for the surname, words but the last are whole; 500 from
the directory is an error, not a refusal. Deliberate differences kept: no «Сервис №…»
lost row. Checks: `tests/search.rs` (tables `search-service-filter`, `people-name-match`, `people-of` + the fake-server
fallback), `tests/finder_lists.rs` (eight `часть названия` scenarios).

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
