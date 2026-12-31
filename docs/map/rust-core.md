# The Rust app: data files, settings, start-up, tray, client — layer by layer, as they were ported from C#

The rules word for word as the rounds left them; where the code is now — `docs/map/rust.md` (since 1.20.0 the window's code is split finer than the sections say).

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
