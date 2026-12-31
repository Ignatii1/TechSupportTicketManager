# The Rust app: the search window and Ctrl+K

The rules word for word as the rounds left them; where the code is now — `docs/map/rust.md` (since 1.20.0 the window's code is split finer than the sections say).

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
