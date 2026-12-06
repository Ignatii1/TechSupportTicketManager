# The app shell: tray, hotkey, autostart, data files, settings, log, build, the Claude relay

`App.xaml.cs`, `Services/` (store, settings, hotkey, autostart), `Services/ClaudeRelay*.cs`. Checks: areas `store`,
`settings`, `relay`.

## Tray icon, badge, tooltip, tray menu

`App.SetupTray`, `UpdateTrayIcon`, `RenderTrayIcon` (drawn at runtime; see the comments about HICON ownership)

## Global hotkey

`Services/HotkeyService.cs` (`RegisterHotKey` on a message-only window; `TryParse` also validates the settings field)

## Autostart

`Services/AutostartService.cs` (HKCU `...\Run`, adds `--minimized`)

## Saving, backups, corrupt-file handling

`Services/TicketStore.cs` (tmp + rename, daily backup, keeps 30, corrupt → `.corrupt-<ts>`); checked by
`TicketBoard.SelfCheck/StoreCheck.cs`, which also pins the file's field names. Reading tries 3 times, 200 ms apart
(≈0.4 s), when the file is held (antivirus, sync — as `AppSettings.ReadText`); still unreadable (held, a directory, no
access, the `.corrupt` move failed) → an `IOException` naming tickets.json (`UnauthorizedAccess` is wrapped into it;
the read goes through the `TicketStore.ReadFile` seam, so the check can deny access as root), and `App.OnStartup`
shows it and shuts down (0.26.1: before, the window never came up but the process kept the single-instance mutex —
every later start exited silently; the exit path is Windows-only verified). Saving settings.json goes through `AppSettings.TrySave` (catches every failure incl. DPAPI,
returns the reason) everywhere except the settings window's «Сохранить», which shows its own error.

## Where data lives

`App.DataDir` (one property, next to the exe)

## Settings file, password encryption; adding a setting

`Services/AppSettings.cs` (DPAPI CurrentUser; the plain password is `[JsonIgnore]`; tmp + rename; `Load` moves a
corrupt file aside and returns the reason, `App` shows it). A new setting touches 5 places — checklist in
`TicketBoard/README.md`

## Error log

`App.LogError` → `errors.log` next to the exe (no rotation)

## Build and packaging

`TicketBoard.csproj` (Release group), `.github/workflows/build.yml`

## Claude via the clipboard: request format, answer text, instructions for Claude

`Services/ClaudeRelay.cs` (`Parse`, `RunAsync`, `Format*`, `Instructions`) + `.SelfCheck.cs`; a new request = a
`RelayVerb` + `Parse` + `RunOne` + `Instructions` + the table in the root README. Wiring: `App.ApplyRelay` /
`OnClipboardChanged` / `BoardSnapshot`, `Services/ClipboardWatcher.cs`; setting `ClaudeRelayEnabled`, UI in
`SettingsWindow`. The user has claude.ai Pro only — **no API key, ever**
