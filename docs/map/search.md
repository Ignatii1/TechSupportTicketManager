# The search window

**This file is the C# window** (the oracle for what a search asks and exports). The Rust window looks and is driven differently since
1.2.0: `docs/map/rust-search.md` § 1.2.0.

`Views/SearchWindow.xaml(.cs)`, `ViewModels/SearchViewModel.cs`, `Services/TaskQuery.cs`, `Services/TicketSearch.cs`.
Checks: areas `search`, `query`, `resolve`.

## Search any tickets (filters, preview, copy, export)

Window: `Views/SearchWindow.xaml(.cs)` + `ViewModels/SearchViewModel.cs` (form → `TicketSearch.ResolveAsync` →
`GetTasksAsync` pages of 50 + «ещё»; selection → preview/copy/export; `_wanted` = what to select in the lists,
`_filling` = code, not the user, is filling them, `IsStale` = the form changed since the list). Opened from the
toolbar (`MainViewModel.SearchRequested`), the tray and `Enter` in the board's search box
(`MainWindow.ServerSearchRequested`, with the words, filters reset, remembered conditions not overwritten —
`_skipRemember`; the form is put back to them when the hidden window is reopened — `_quickMode`,
`OpenAsync(restoreQuick)`) — all wired in `App.OnStartup`. «+ На доску» goes through `MainViewModel.AddKnown` (id, url
and title are known — no text parsing). «Не больше, заявок» (`Limit`; **0 = everything**, no upper ceiling) belongs to
the export only: the search never validates it. An export of ≥ `SearchViewModel.ConfirmFrom` (2000) tickets asks first
through the injectable `Confirm` callback (the window sets it to `AskWindow.Ask`, the harness leaves it null or
answers); with no conditions at all the resolver adds the note «Условий нет…» (`TaskQuery.IsUnrestricted`). Query
model + URL: `Services/TaskQuery.cs` (every list filter of the API doc, pp. 14-20:
`ExecutorIds`/`CreatorIds`/`ServiceIds`/`TypeIds`/`StatusIds`, `ObserverIds` (0.21.0, the form's «Наблюдатель» —
`SearchFilter.ObserverMine`/`Observer`; ticking observer «Я» clears executor «Я», which is on by default and ANDs with
it — `OnObserverMineChanged`, not while the code fills the form, `_applying`; both ticked by hand → a note from
`TicketSearch.ResolveAsync`, and so does an observer name with executor «Я» (0.22.0: only my tickets with that
observer); unseen live, so `Outside` also skips a row whose `ObserverIds` lack every asked one, and `OutsideWords`
names the condition in the export's summary and the window's warning; `RowFields` carries `ObserverIds,Observers` for
saved filters), `search`, `Created`/`Changed`/`Closed` `…MoreThan`/`…LessThan`, `filterid`, `archive`+`inactive`,
`Sort` = «Поле asc|desc» (default `Changed desc`; `StableSort` = `Created asc, Id asc` for reading everything);
`Outside`/`PastEnd` = the guards for a silently ignored date filter). Form → query: `Services/TicketSearch.cs`
(`SearchFilter` is what `AppSettings.LastSearch` stores; names → ids through `api/user?search=` (refused → by tickets,
§ 0.26.0 below), service + children by
`Path`, closed/open statuses as in F5, dates `дд.мм.гггг` → period). Reference lists (services, task types, saved
filters, users): `HttpIntraserviceClient.GetServicesAsync`/`GetTaskTypesAsync`/`GetSavedFiltersAsync`/`FindUsersAsync` +
`ParseRefs`; services fall back (refused **or empty**) to `for=filtertasks`, then to the `Services` block of the
latest 1000 tickets (`GetTaskServicesAsync`) — but not on a transient error or 401 (a partial list would stick for the
session) — and `SearchViewModel.ServiceNote` under the field says which list it is or why it is empty; with a partial
list (`_servicesPartial`) labels are flat (sorted by name); a remembered service missing from a partial or failed list
stays as «Сервис №…» (`_referencesTried` tells «failed» from «not read yet», so it is set before the lists are filled)
and a search with children says that children come only from that list; a 500 on the directory counts as a refusal
(fallbacks run), and an error names both causes; the board's quick search (`StartWithAsync`) loads missing lists in
the background; the other lists' failures go to `Notes` at the top of the conditions. Totals: `FoundNum` shows a
capped total as «1 000+», the export button and the confirm question (`ConfirmTitle`/`ConfirmText`/`ExportCount`)
don't invent a number then. The board's quick search and the relay's `TB search` still use `SearchAsync` (20 newest).

## A service by part of its name; a person without the user directory (0.26.0)

- `TicketSearch.FilterServices(services, text, partial)` → (Shown, Matched): every word (whitespace-split) is a
  substring of the chain «ancestor names from the list (by `Path`, own id excluded) + own name», `OrdinalIgnoreCase`,
  «ё» = «е» (`Fold`); Shown keeps the list's order and, in a full list only, adds the ancestors of a match. The window's
  `SearchViewModel.ServiceSearch` («часть названия» over the service ComboBox) is not a query field and not saved:
  `FillChoices` shows `Shown` (the wanted service, if hidden, right after «— любой —»; the lost «Сервис №…» row as
  before; a hidden chosen one is labelled flat — no parents above it); typing only refills (under `_filling`) and never
  chooses — not even a unique match: an auto-choice on the first letter silently replaced a chosen service (the final
  check of the round); `ApplyFilter` refills too, so a restored service the text hides is shown and chosen; «Сбросить»
  empties it. Checks: `resolve`
  (`ServiceFilterSelfCheck`), `search` (block 23); table `search-service-filter`.
- `FindPeopleAsync`: the directory (`api/user?search=`) refused with HTTP 401 or 403 (500 is a failure, not a refusal:
  the old error) → `FindPeopleInTasksAsync`:
  `GetTaskPeopleAsync(rest)` — one page of 1000 tickets under the form's other conditions (`rest`, built in
  `ResolveAsync` before any person lookup: statuses, services, type, dates, words, saved filter, archived), `count=false`
  (400 → once with the count), `fields=Id,Creator,CreatorId,Executors,ExecutorIds,Observers,ObserverIds` unless a
  saved filter already sends `RowFields`, 30 s. `PeopleOf` pairs ids with names (creator; executors and observers by
  position, only equal counts — ponytail: that order was never seen live with two or more people); `NameMatches` —
  tokens split on whitespace and dots, per place i: the name's token an initial (one UTF-16 unit) and i > 0 → the typed
  token starts with it; else the typed token one letter or the last one → the name's token starts with it; else the
  two are equal (so «Иванов Иван» ≁ «Иванова И. И.», «Иванов» ≁ «И. Петров»); per id the longest matching name. 1–10 →
  a note «… (по заявкам — справочник сотрудников закрыт)»; > 10 → «уточните»; none → the closed directory (code) and
  either «просмотрено: N — сузьте условия» (the page says there is more: `HasNextPage`, else total > rows or a full
  page) or «во всех заявках (их N) — проверьте фамилию»; tickets failed too → both answers. Other directory
  failures → as before. Live: the user's account got 401 «Authorization has been denied for this request» on the
  directory while tickets were readable (2026-12-02). ponytail: a person outside the latest 1000 tickets of those
  conditions isn't found — the text says to narrow them. Checks: `resolve` (`NameMatchSelfCheck`, `PeopleOfSelfCheck`,
  `PeopleFallbackSelfCheck`); tables `people-name-match`, `people-of`.
