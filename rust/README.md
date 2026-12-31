# TicketBoard на Rust — основное приложение (с 1.0)

Зачем: размер, память и скорость (C#-exe — 65,6 МБ, самодостаточный .NET с WPF). Что умеет и чего нет — `RELEASE.md`;
решения и проверки — `docs/HISTORY.md` (2026-11-06, 2026-11-07). Только Windows; на Linux собирается для проверок и снимков окна.

```
cd rust
cargo test                         # все проверки (~5 с после сборки); окно — программной отрисовкой, без экрана
cargo clippy --all-targets         # и под Windows: --target x86_64-pc-windows-gnu (DPAPI, реестр, память, клавиша)
cargo run --example shot -- <папка>  # снимки: board-*.png (light, dark, wide, tall, narrow), palette-*.png, centre-*.png, drag.png, capture.png, search*.png
cargo build --release              # exe: target/release/TicketBoard(.exe)
```

- `src/board.rs` — `tickets.json` (формат TicketBoard.exe: все поля `Ticket` в том порядке, в каком их пишет C#; чужие
  поля сохраняются) и правила доски: возраст, скрытые «Готово», лимит, перенос, заметки, новая карточка.
- `src/store.rs` — запись `tickets.json` как `TicketStore`: через `.tmp`, копия за день в `backups/`, 30 копий.
- `src/single.rs` — хозяин доски один: мьютекс TicketBoard.exe; не наш — доска только читается.
- `src/journal.rs` — `errors.log` (только у своей доски); `src/capture.rs` — быстрое добавление; `src/sync.rs` — что ⟳
  меняет в карточке (`Apply`); `src/refresh.rs` — импорт моих и F5 без окна (что добавить, что перечитать, что закрыто,
  итог и вопрос о переносе); `src/hotkey.rs` — клавиша из настроек; `src/clipboard.rs` — текст из буфера.
- `src/search.rs` — правила окна поиска (шаги 3.2, 3.3): условия → запрос (`TicketSearch.ResolveAsync`, даты — свой
  разбор с правилами точного разбора .NET; сервис «с вложенными», тип, сохранённый фильтр, один статус), список найденного
  по страницам, подписи строк и справочников; `src/app/finder.rs` — само окно (`ui/search.slint`): Enter
  в поиске доски, кнопка «Поиск заявок», трей, справочники при первом показе, «Показать ещё», просмотр, «+ На доску».
  Проверки — `tests/search.rs`, `tests/query.rs`, `tests/directories.rs`, `tests/finder*.rs`, таблицы сверки
  `tests/parity/search-*.tsv`. С 0.14.0 (как TicketBoard.exe 0.26.0): поле «часть названия» над списком сервисов
  (`filter_services`; в окне — `shown_services`, `apply_form`) и человек по заявкам, когда справочник сотрудников
  закрыт (`find_people_in_tasks`, `name_matches`, `people_of`, `Client::get_task_people`); таблицы
  `search-service-filter`, `people-name-match`, `people-of`.
- `src/export.rs` — текст заявки для агента (слой 4, шаг 1): формат файла базы знаний 8 (`KnowledgeExport.Format`),
  скрытые пароли (`Secrets`), факты истории (`TicketHistory`), чтение карточки и всей переписки (`BuildAsync`); окно
  поиска показывает его в просмотре и кладёт в буфер («Копировать»). Проверки — `tests/export.rs`,
  `tests/export_read.rs`, `tests/finder_copy.rs`, таблицы сверки `tests/parity/export-*.tsv`.
- `src/export/files.rs`, `src/export/run.rs` — файлы базы знаний (слой 4, шаг 2): имена, места, свойства, лежащие
  вложения, запись через временный файл, оглавления (`KnowledgeExport.Files`/`.Attachments`) и выгрузка выбранных
  (`ExportRowsAsync`: по 4, повторы, выключатель, проверка записанного). Проверки — `tests/export_files.rs`,
  `tests/export_rows.rs`, `tests/finder_export.rs`, таблицы сверки `tests/parity/export-*.tsv`.
- `src/export/table.rs` и `export_found` в `src/export/run.rs` — слой 4, шаг 3: таблица базы `tickets.csv`, `SCHEMA.md`,
  заготовка `CLAUDE.md` (`KnowledgeExport.Table`) и выгрузка всего найденного (`RunInTurnAsync`: список страницами по 200,
  «не больше», второй проход, примечания итога). Проверки — `tests/export_table.rs`, `tests/export_found.rs`,
  `tests/finder_found.rs`, таблицы сверки `tests/parity/table-*.tsv`, `export-table.tsv`, `export-found-*.tsv`.
- Скачивание вложений (слой 4, шаг 4): `Client::download_file` в `src/intraservice/files.rs` (`DownloadFileAsync`; куда
  ведёт переадресация — `src/intraservice/redirect.rs`, по таблице `redirect-path` из ответов настоящего HttpClient),
  правила и настройка «Вложения в базу знаний» — `src/export.rs`, `src/settings/mod.rs`; в выгрузке — `src/export/files.rs`
  (`save_files_with`, `move_when_free`, правило Git LFS) и `Job::download` в `src/export/run/ticket.rs`. Проверки —
  `tests/download.rs`, `tests/export_attachments.rs`, таблицы сверки `settings-attachments`, `attachment-html`,
  `redirect-path`, `export-files-note`, `export-progress-bytes`.
- Автовыгрузка закрытых и зеркало (слой 4, шаг 5): правила — `src/export/closed.rs` (`ClosedExport.cs`), заход —
  `src/export/pass.rs` (`RunAsync`), между заходами, отметка (с 0.15.0 — в `settings.json`, как у C#) и строка трея —
  `src/autoexport.rs` (`MainViewModel.AutoExport.cs`), таймер и подсказка трея — `src/app.rs`, `src/main.rs`; очередь
  записи (одна выгрузка за раз) и учёт по заявкам — `src/export/run.rs`. Проверки — `tests/autoexport_rules.rs`,
  `tests/autoexport_pass.rs`, `tests/autoexport_app.rs`, `tests/export_turn.rs`, таблицы сверки `autoexport-*`,
  `settings-autoexport`.
- Автообновление доски (слой 5, `MainViewModel.AutoSync.cs`): заход в три части — снимок доски, чтение в потоке
  (`src/autosync/read.rs`: мои открытые, выпавшие по одной — не больше 20 за заход, переписка, чей `Changed` сдвинулся, —
  не больше 10), одно применение в потоке окна (`src/autosync/apply.rs`: статусы, новые во «Входящие», закрытые, снова
  открытые, переданные, бейдж, ответ инициатора, лог по разу); тексты уведомления и строка заголовка —
  `src/autosync/news.rs`; список «не возвращать на доску» — `src/autosync/skip.rs` (с 0.15.0 — `AutoSyncSkipIds` в
  `settings.json`, как у C#; прежний `autosync-rs.json` переносится один раз); окно — `src/app/autosync.rs` (один таймер с автовыгрузкой, уведомление и щелчок,
  «прочитано»), уведомление Windows — `src/notify.rs`. Проверки — `tests/autosync_*.rs`, `tests/notify.rs`, таблицы
  сверки `autosync-one-line`, `autosync-who-now`, `settings-autosync`.
- `src/settings/mod.rs` — `settings.json`, как `AppSettings`: чтение (с комментариями и висячими запятыми; нет файла,
  испорчен, не прочитан — правила и тексты C#) и с 0.15.0 запись — все поля C# на месте, незнакомые тоже, пароль как
  был. `src/startup.rs` — порядок запуска (мьютекс, проба записи в папку, `tickets.json`), как `App.OnStartup`.
- С 0.16.0 настройки меняются на ходу, как у TicketBoard.exe: `src/settings/form.rs` — правила формы (числа, адрес,
  клавиша, шаблон; таблицы `settings-form-*`), `src/app/settings.rs` — окно «Настройки» (`SettingsWindow`, поле пароля —
  `PasswordBox` без копирования), `src/app/apply.rs` — применение в порядке `App.ApplySettings` (смена учётной записи
  забывает её следы, заход во время сохранения отбрасывается); `src/tray.rs` — пункты меню трея и тексты уведомлений,
  `src/autostart.rs` — автозапуск (`HKCU\…\Run`, значение `TicketBoard`, `--minimized` — старт в трее). Проверки —
  `tests/settings_form.rs`, `tests/settings_window.rs`, `tests/settings_apply.rs`, `tests/tray.rs`, `tests/hotkey_route.rs`.
- С 0.17.0 в панели — вложения, как у TicketBoard.exe: `src/attachments.rs` — имена (`save_name`, `cache_path`,
  `runs` — таблицы сверки `attach-*`) и папка кэша `%TEMP%\TicketBoard\files\<ключ сервера>\<номер>` (ключ — FNV-1a
  адреса, не SHA-256 C#: кэши двух программ не общие); `Client::file_size` — размер без скачивания (`Range: bytes=0-0`);
  `src/app/attachments.rs` — строки, пробы размера по одной, «Открыть» (кэш, запускаемые — только показ в папке),
  «Сохранить…», повторы и ход; `src/shell.rs` — шов вызовов Windows (`ShellExecute`, `explorer /select`,
  `AssocIsDangerous`, окно «Сохранить», поток `Zone.Identifier`; проверки подменяют его — `App::use_shell`). Меню
  карточки по правой кнопке — `ContextMenuArea` в `ui/card.slint`. Проверки — `tests/attachments.rs`,
  `tests/panel_files*.rs` (сценарии `PanelCheck` C#), `tests/card_menu.rs`.
- С 0.18.0: `src/conversation.rs` — история → строки «Переписки» (`ToRows` C#, таблица `conversation-rows`);
  `src/export/ask.rs` — текст «Спросить базу знаний» (`request`, `cut`, `whole` — таблицы `ask-*`) и где файл заявки в
  базе (`file_in_base`: есть / устарел / нет / не проверить); `src/app/ask.rs` — кнопки «В базу знаний» (движок выгрузки
  без очереди: `Options.queue = false`, `Turn::busy`) и «Спросить базу знаний» (номер последовательности буфера — шов
  `App::use_clipboard_sequence`). Проверки — `tests/conversation.rs`, `tests/ask.rs`, `tests/panel_conversation.rs`,
  `tests/panel_ask.rs`, `tests/panel_export.rs`.
- С 0.19.0: `src/tray.rs` — значок трея рисуется сам (`icon`: глиф из кадров .ico C# в `ui/tray/`, число «Входящих»,
  точка перегруза) и подсказка (`tip`); числа — по всем карточкам (`App::tray_badge`); клавиши доски и пустые состояния
  — в `ui/board.slint` и `refresh_in`; клавиши списка окна поиска, пауза просмотра и кэш текстов — `src/app/finder.rs`
  (`list_key`, `use_preview_delay`). Проверки — `tests/tray.rs`, `tests/tray_board.rs`, `tests/board_window.rs`,
  `tests/capture.rs`, `tests/finder_rows.rs`, `tests/finder_copy.rs`.
- С 1.0.1: значок exe — `ui/app.ico` (тот же, что у C#); `src/winres.rs` делает из него `.res`, как `rc.exe`, `build.rs`
  отдаёт его компоновщику MSVC. Проверка — `tests/winres.rs` (golden `tests/golden/app.res` от `llvm-rc`).
- **С 1.20.0 код окон разложен по темам** — коротко, где что лежит: `docs/map/rust.md` → «The shape of the code». Файл не длиннее 1 000 строк, функция — 100 (`tests/architecture.rs`);
  разметка — `ui/board.slint` (окно и клавиши) и файлы частей рядом. Менялась разметка — снимки до и после должны совпасть: `faketime -f '2027-03-17 12:00:00' target/debug/examples/shot <папка>`.
- С 1.21.0: запросы для консоли 1С — правила `src/queries.rs` (шаблоны базы `queries/*.md`, номера, подстановка, ответ), раздел карточки —
  `src/app/queries.rs`. Проверки — `tests/queries.rs`, `tests/queries_app.rs`.
- С 1.19.0: сбой фоновой работы — ответ её раздела — `src/app/work.rs` (все потоки окна), `src/crash.rs` (обработчик паники, что из её слов идёт в журнал); время — только из
  `src/clock.rs`; устройство кода держит `tests/architecture.rs`. Проверки на другом дне — `TB_DAY=2028-02-29 cargo test`; сторонние библиотеки — `cargo deny check` (`deny.toml`).
  Проверки — `tests/{crash,work_*,architecture,broken_input}.rs`.
- С 1.12.0: текст на снимках — `src/ocr.rs` (одна картинка, распознавание Windows), `src/export/texts.rs` (файл `texts/…`), `src/export/texts_queue.rs` (очередь за
  заход). Проверки — `tests/{ocr,texts,texts_queue,autoexport_texts,centre_texts}.rs`; само распознавание — только на Windows (CI, по-английски).
- С 1.11.0: кто молчит после нас — `silent_days` в `src/knowledge.rs`, отметки доски — `src/app/silence.rs`; о новой версии — `src/update.rs` (вопрос GitHub) и
  `src/app/update.rs` (полоса). Проверки — `tests/{silent_board,silent_look,update,update_window}.rs`.
- С 1.10.0: чей ход в `OPEN.md` — `last_word` и `open_index` в `src/knowledge.rs`, что не слова человека — `read::Comment::automatic`. Проверки —
  `tests/knowledge_open.rs`, `tests/autoexport_open.rs`.
- С 1.9.0: «Из базы знаний» в панели — разбор заявки и статьи агента: текст без разметки и подбор — `src/pages.rs`, раздел — `src/app/pages.rs`
  (спрашивает тот же поток, что «Похожие», — `src/app/similar.rs`). Чем решили — `src/export/solution.rs`, колонка `solution` таблицы. Проверки —
  `tests/pages.rs`, `tests/pages_window.rs`, `tests/solution.rs`.
- С 1.8.0: база знаний в `Ctrl+K` — указатель `src/export/index.rs` (строка на заявку в `base-index.tsv`, читается потоком), группа и просмотр —
  `src/app/palette/base.rs`. Проверки — `tests/base_index.rs`, `tests/palette_base.rs`, `tests/palette_base_layout.rs`.
- С 1.7.0: доска без Интрасервиса и свои названия колонок — выключатель и названия в `src/settings/mod.rs`, `board::Columns`, глобальное свойство
  окон `Mode` (`ui/common.slint`, ставит `App::show_mode_of` в `src/app/apply.rs`). Проверки — `tests/own_*.rs`, `tests/settings_own.rs`.
- С 1.6.0: «Похожие решённые» в панели — правила `src/similar.rs` и `src/words.rs` (основы слов), чтение файлов базы обратно —
  `src/export/read.rs` и `export::table::read`, окно — `src/app/similar.rs`. Образец, по которому подобраны числа, — `tests/similar/`.
- С 1.5.0: окно «База знаний» — правила `src/centre.rs`, окно `src/app/centre.rs` и `ui/centre.slint`; состояние git без записи — `Git::state`,
  итог захода числами — `autoexport::Report`, объём папки — `export::files::volume`. Проверки — `tests/centre*.rs`, `tests/repaint_centre.rs`,
  `tests/git_sync.rs`.
- С 1.4.0: быстрый поиск поверх доски (Ctrl+K) — `src/app/palette.rs`, `ui/palette.slint`; запрос и чтение заявки — общие с окном поиска
  (`finder::{Query, TextJob}`), база знаний — с панелью (`ask::Job`), `Tab` и слова строки — `src/conditions.rs`. Проверки —
  `tests/palette.rs`, `tests/palette_actions.rs`, `tests/repaint_palette.rs` (общее с `repaint.rs` — `tests/common/repaint_kit.rs`).
- С 1.3.0: доска как у C# — `ui/board.slint` (общие кнопки, поле поиска, цвета — `ui/common.slint`), место переноса и стрелки —
  `Board::place`, `Board::neighbour` в `src/board.rs`, строки моделей на месте — `put` в `src/app/rows.rs`. Проверки —
  `tests/board_look.rs` (места и размеры), `tests/board_panel.rs` (что делают поля, списки, цвета, переносы), `tests/repaint.rs`
  (110–175 %). Элементы они ищут по доступным именам — `tests/common/look.rs` на `i-slint-backend-testing`; имена есть только в
  отладочной сборке (`build.rs`).
- С 1.2.0: окно поиска «как в почте» — `ui/search.slint` (общее с доской — `ui/common.slint`), правила строки и фишек —
  `src/conditions.rs`, окно — `src/app/finder.rs`, `src/app/finder/line.rs`, `src/app/finder/base.rs`; проверки —
  `tests/conditions.rs`, `tests/finder_{line,ticks,base,preview,keys}.rs`, `tests/settings_presets.rs`.
- С 1.1.0: база знаний сама — `src/knowledge.rs` (какие карточки открыты, текст `OPEN.md`), `src/git.rs` (commit и push
  папки базы git'ом пользователя), `AutoExport::open_pass` в `src/autoexport.rs` (открытые — в базу, `OPEN.md`, git после
  каждого захода); выключатели `KnowledgeOpenTickets`, `KnowledgeGitPush` (включены по умолчанию). Проверки —
  `tests/knowledge_open.rs`, `tests/git_sync.rs`, `tests/autoexport_open.rs`, `tests/settings_knowledge.rs`.
- С 1.0.2: `src/app/repaint.rs` — кадр целиком: `Epoch::bump` (`repaint-epoch` + 1) при показе окна нашим путём и
  фильтр событий winit (`slint::winit_030`) — после каждого `Resized`, чтобы окно, развёрнутое из панели задач, не
  оставалось пустым. Проверка — `tests/shown_again.rs`.
- `src/dpapi.rs` — пароль: DPAPI CurrentUser, без энтропии, base64.
- `src/intraservice/` — клиент Интрасервиса (слой 1, перенос `HttpIntraserviceClient`): `mod.rs` — типы и запросы
  (карточка, страница истории, пользователь, статусы, «Проверить», список по отбору, «мои открытые»), журнал `Log`,
  прокси Windows в диагностике; `parse.rs` — разбор всех ответов (имена полей API — только там); `html.rs` — html → текст
  своими сканерами (без регулярок: полный `regex` — +1,4 МБ) и сущности; `errors.rs` — тексты ошибок; `charset.rs` —
  тело по BOM и `charset`; `query.rs` — адрес списка (`TaskQuery`).
- `src/rules.rs` — правила автообновления (`AutoSyncRules`) и закрытые статусы; `src/link.rs` — ссылка и номер в тексте
  (шаблон из настроек — `regex-lite`, +83 КБ).
- `src/metrics.rs` — размер exe, память, время от запуска процесса.
- Отбор доски (3.1) — `Filter` и `Ticket::matches` в `src/board.rs` (как `Matches`), время запуска по этапам —
  `metrics::startup_text` и отметки в `src/main.rs`.
- `src/app.rs` — доска → модели Slint, выбор, правки (запись через 600 мс и при выходе), панель, окно добавления, ⟳ с
  перепиской, импорт и F5 в потоках, окна поверх доски по очереди, тихое чтение открытой карточки и её переписки (пауза
  400 мс, свежесть 2 мин), двойной щелчок по карточке и ↗ — ссылка, пустая доска и пустые «Входящие», числа для значка
  трея; `src/tray.rs` — меню трея, подсказка и сам значок (глиф, число «Входящих», точка перегруза); `src/main.rs` — окно,
  трей, клавиша (переключает быстрое добавление), мьютекс, таймер автообновления и автовыгрузки.
- **Таблицы сверки** — `tests/parity/*.tsv`: входы и ответ кода C# на них. Ответы пишет сам C#
  (`dotnet run --project TicketBoard.SelfCheck -- parity --write` из корня) и он же сверяет таблицу с собой (область
  `parity`); здесь таблицу читает `common::parity_mismatches` и называет все строки, где перенос ответил иначе
  (`tests/search.rs`; сам читатель — `tests/parity.rs`). Ответ руками не вписывается. Подробно —
  `docs/map/selfcheck.md` → «Parity tables».
- Проверки — `tests/*.rs`: образцы C#-проверок один в один (`parse`, `html`, `errors`, `query`, `rules`, `link`,
  `store` — образец `StoreCheck` и золотой текст, `capture`, `sync`, `refresh`), клиент — против поддельного сервера с
  маршрутами (`tests/common`), окно — `ui.rs` (и запись, и режим чтения; ответы потоков — `pump_until` с условием). Мутанты:
  `CARGO_PROFILE_DEV_DEBUG=0 cargo mutants -j 4 -f <файл> -C=--test -C=<проверки>` (копии, рабочее дерево не
  трогается; `-C` — собирать только эти проверки, ~8 с на мутанта).
- `ui/board.slint` — окно (Slint 1.18, стиль Fluent, программная отрисовка); цвета — из `Themes/Tokens.*.xaml`.
- CI — `.github/workflows/rust.yml` (windows-latest): выпуск — по `release_tag`; `v1.x.y` — полный («последний»), `rust-…`
  — пре-релиз. C#-версия (`build.yml`) выпускает только `v0.*`.
