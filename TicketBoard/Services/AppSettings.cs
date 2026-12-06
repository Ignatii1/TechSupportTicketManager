using System.Diagnostics;
using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using TicketBoard.Models;

namespace TicketBoard.Services;

/// <summary>Статус Интрасервиса в настройках: номер и название, каким его прочли из справочника.</summary>
public sealed record StatusRef(int Id, string Name);

/// <summary>settings.json рядом с exe — правится руками, читается при старте.</summary>
public sealed class AppSettings
{
    /// <summary>Глобальный хоткей окна быстрого добавления. Формат: Ctrl+Shift+Space, Win+Alt+T, ...</summary>
    public string Hotkey { get; set; } = "Ctrl+Alt+Space"; // не Win+Shift+Space — это смена раскладки в Windows

    /// <summary>Регулярка, вытаскивающая номер заявки из ссылки или текста. Группа 1 — номер.
    /// По умолчанию: …/Task/View/702180, «#702180», «№ 702180». Если не совпало — берётся последнее число в ссылке.
    /// Поле целиком из 4–8 цифр считается номером мимо этой регулярки.</summary>
    public string IntraserviceIdPattern { get; set; } = @"(?:Task/View/|[#№]\s?)(\d{4,8})";

    /// <summary>API Интрасервиса: адрес сайта (https://helpdesk.company.ru) и логин/пароль пользователя — у API только базовая авторизация.
    /// Пусто — API выключен.</summary>
    public string IntraserviceBaseUrl { get; set; } = "";
    public string IntraserviceLogin { get; set; } = "";

    /// <summary>Пароль в памяти. В файл не пишется — только зашифрованным, см. IntraservicePasswordProtected.</summary>
    [JsonIgnore] public string IntraservicePassword { get; set; } = "";

    /// <summary>Пароль, зашифрованный DPAPI под текущего пользователя Windows (base64).
    /// Не расшифровался (другой пользователь / другая машина) — пароль пустой, API выключен.</summary>
    public string IntraservicePasswordProtected
    {
        get => Protect(IntraservicePassword);
        set => IntraservicePassword = Unprotect(value);
    }

    public int HideDoneOlderThanDays { get; set; } = 7;
    public int WipLimit { get; set; } = 5;

    /// <summary>Дней в колонке, после которых заявка считается просроченной (красный). За день до этого — жёлтый. «Готово» не подсвечивается.</summary>
    public int OverdueDays { get; set; } = 3;

    /// <summary>Названия статусов Интрасервиса, которые считаем закрытыми при импорте, сверх признаков
    /// «Заявка выполнена» и «Конечный». Правится руками в settings.json.</summary>
    public string[] ClosedStatusNames { get; set; } = { "Выполнена", "Ожидание ответа с автозакрытием", "Закрыта", "Отменена" };

    /// <summary>Автообновление: раз в столько минут новые заявки на меня — во «Входящие», статусы — на карточки,
    /// о закрытых — уведомление (MainViewModel.AutoSync.cs). 0 — выключено.</summary>
    public int AutoSyncMinutes { get; set; } = 5;

    /// <summary>Служебное, правится само: номера, которые автообновление не добавляет на доску, — удалённые с доски
    /// и открытые на момент первого автообновления (прошлое приносит импорт). null — автообновление ещё не запускалось.</summary>
    public int[]? AutoSyncSkipIds { get; set; }

    /// <summary>Служебное, правится само: учётная запись (AccountKey), к которой относятся AutoSyncSkipIds и признаки
    /// «была в моих открытых» на карточках. Не совпала с текущей — сменили сервер или логин (в настройках или руками
    /// между запусками): всё это собирается заново. null — ещё не запоминали.</summary>
    public string? AutoSyncAccount { get; set; }

    /// <summary>Автовыгрузка в папку выгрузки (KnowledgePath; Services/ClosedExport.cs) — какие заявки, решает AutoExportReach.
    /// Выключено по умолчанию. Имя — с тех пор, как она брала только закрытые (поле settings.json не переименовываем).</summary>
    public bool AutoExportClosed { get; set; }

    /// <summary>Какие заявки автовыгрузка держит в базе знаний: мои закрытые (при каждом автообновлении; по умолчанию), все
    /// закрытые или все заявки — зеркало, раз в час (ExportReach).</summary>
    public ExportReach AutoExportReach { get; set; } = ExportReach.Mine;

    /// <summary>Служебное, правится само: отметка автовыгрузки — закрытые, изменённые до неё, уже разобраны (ExportMark).
    /// null — ещё не выгружала; сбрасывается вместе с остальным при смене учётной записи.</summary>
    public DateTimeOffset? AutoExportSince { get; set; }

    /// <summary>Служебное, правится само: номера заявок, разобранных в минуту отметки, — сервер вернёт их снова.</summary>
    public int[]? AutoExportSeen { get; set; }

    /// <summary>Служебное, правится само: папка, к которой относится отметка. Папку выгрузки сменили — отметка заново, с
    /// недели назад: заявки до неё лежат в прежней папке, а не в новой.</summary>
    public string? AutoExportDir { get; set; }

    /// <summary>Служебное, правится само: охват, для которого записана отметка (null — «мои», так писали 0.21 и раньше). Охват
    /// стал шире — отметка заново, с недели назад: узкий заход пропускал то, что нужно широкому (ClosedExport.MarkServes).</summary>
    public ExportReach? AutoExportMarkReach { get; set; }

    /// <summary>Чьи вложения выгрузка кладёт в базу знаний (files/ и files-lfs/ рядом с tickets/): моих заявок — по умолчанию,
    /// всех выгружаемых или никаких. Касается и автовыгрузки, и выгрузки из «Поиска заявок».</summary>
    public AttachmentScope KnowledgeAttachments { get; set; } = AttachmentScope.Mine;

    /// <summary>Папка выгрузки для базы знаний (Services/KnowledgeExport.cs); пусто — «knowledge» рядом с exe. Можно указать
    /// папку внутри хранилища Obsidian — файлы появятся прямо там.</summary>
    public string KnowledgeDir { get; set; } = "";

    /// <summary>Последние условия окна поиска — оно открывается с ними (и выгрузка тем же отбором — одной кнопкой). null —
    /// ещё не искали или из settings.json, поправленного руками. Прежний LastExport (до 0.12.0) не читается: его
    /// условия — «мои закрытые за год» — окно предлагает и без него.</summary>
    public SearchFilter? LastSearch { get; set; }

    /// <summary>Отвечать Claude через буфер обмена (Services/ClaudeRelay.cs): скопированный блок «TB …» заменяется ответом.
    /// Выключено по умолчанию — без этого TicketBoard в буфер не заглядывает.</summary>
    public bool ClaudeRelayEnabled { get; set; }

    /// <summary>Писать в Интрасервис: комментарий из панели заявки (этап 8). Выключено по умолчанию — без этого TicketBoard
    /// только читает.</summary>
    public bool AllowIntraserviceWrite { get; set; }

    /// <summary>Предлагать сменить статус в Интрасервисе, когда карточку переносят руками (этап 8, шаг 2). Выключено по
    /// умолчанию.</summary>
    public bool AllowStatusWrite { get; set; }

    /// <summary>Какой статус Интрасервиса предлагать при переносе в колонку: номер и название (название — чтобы узнать
    /// статус другого сервера под тем же номером). Нет колонки — «не менять». null — ничего не назначено.</summary>
    public Dictionary<TicketStatus, StatusRef>? StatusOnMove { get; set; }

    /// <summary>Какая это учётная запись: адрес без «/» на конце и логин, без учёта регистра (null — из settings.json,
    /// поправленного руками). Сменилась — всё, что автообновление помнило о «моих» заявках, относится к прежней.</summary>
    [JsonIgnore] public string AccountKey =>
        $"{(IntraserviceBaseUrl ?? "").Trim().TrimEnd('/')}|{(IntraserviceLogin ?? "").Trim()}".ToLowerInvariant();

    /// <summary>Та же папка выгрузки — две настройки (пусто — «knowledge» рядом с exe) ведут в одно место: по полному пути,
    /// без учёта регистра и косой черты в конце.</summary>
    public static bool SameFolder(string a, string b, string dataDir) =>
        string.Equals(FullFolder(a, dataDir), FullFolder(b, dataDir), StringComparison.OrdinalIgnoreCase);

    private static string FullFolder(string setting, string dataDir)
    {
        var path = FolderOf(setting, dataDir);
        try { return Path.TrimEndingDirectorySeparator(Path.GetFullPath(path)); }
        catch (Exception ex) when (ex is ArgumentException or NotSupportedException or PathTooLongException) { return path.TrimEnd('\\', '/'); }
    }

    private static string FolderOf(string setting, string dataDir) =>
        string.IsNullOrWhiteSpace(setting) ? Path.Combine(dataDir, "knowledge") : setting.Trim();

    /// <summary>Куда выгружать на самом деле: KnowledgeDir или «knowledge» рядом с exe.</summary>
    public string KnowledgePath(string dataDir) => FolderOf(KnowledgeDir, dataDir);

    /// <summary>Названия закрытых статусов из ClosedStatusNames — для импорта, F5, автообновления и выгрузки. Список
    /// правится руками, поэтому терпим пустые строки, лишние пробелы и отсутствие самого списка.</summary>
    public HashSet<string> ClosedNames() => (ClosedStatusNames ?? Array.Empty<string>())
        .Where(n => !string.IsNullOrWhiteSpace(n)).Select(n => n.Trim()).ToHashSet(StringComparer.OrdinalIgnoreCase);

    /// <summary>Ссылка на заявку в веб-интерфейсе Интрасервиса; без адреса — пусто.</summary>
    public string TicketUrl(int id)
    {
        var b = IntraserviceBaseUrl.Trim().TrimEnd('/');
        return b.Length > 0 ? $"{b}/Task/View/{id}" : "";
    }

    private static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Converters = { new JsonStringEnumConverter() },
        // файл правят руками — лишняя запятая или комментарий не повод сбрасывать настройки
        AllowTrailingCommas = true,
        ReadCommentHandling = JsonCommentHandling.Skip,
    };

    /// <summary>Шифрование пароля (DPAPI) — шов самопроверки: проверка подменяет его на сбой, чтобы убедиться, что запись
    /// настроек не роняет вызывающего.</summary>
    internal static Func<byte[], byte[]> Encrypt { get; set; } = bytes => ProtectedData.Protect(bytes, null, DataProtectionScope.CurrentUser);

    private static string Protect(string plain) => plain.Length == 0 ? ""
        : Convert.ToBase64String(Encrypt(Encoding.UTF8.GetBytes(plain)));

    /// <summary>Save, который не бросает: "" — записано, иначе причина. Ловит и сбой DPAPI, не только диск.</summary>
    public string TrySave(string dir)
    {
        try { Save(dir); return ""; }
        catch (Exception ex) { return ex.Message; }   // не только диск: пароль при записи шифруется (DPAPI)
    }

    private static string Unprotect(string? stored)
    {
        try
        {
            return string.IsNullOrEmpty(stored) ? ""
                : Encoding.UTF8.GetString(ProtectedData.Unprotect(Convert.FromBase64String(stored), null, DataProtectionScope.CurrentUser));
        }
        catch { return ""; }
    }

    public static string PathFor(string dir) => Path.Combine(dir, "settings.json");

    /// <summary>Файл есть, но не прочитан — в памяти дефолты. Первая запись не затирает его, а отодвигает в .unread-….</summary>
    private bool _unread;

    /// <summary>Настройки из settings.json; нет файла — дефолты и новый файл. problem — почему взяты дефолты при
    /// существующем файле (для лога и уведомления); пусто — всё в порядке.</summary>
    public static AppSettings Load(string dir, out string problem)
    {
        problem = "";
        var path = PathFor(dir);
        if (File.Exists(path))
        {
            // в тексте проблемы суть — первой: уведомление режется с конца, а подробности всё равно в errors.log
            static AppSettings Unread() => new() { _unread = true };
            string text;
            try { text = ReadText(path); }
            catch (Exception ex)
            {
                problem = $"settings.json не прочитан — перезапустите приложение; пока настройки по умолчанию, файл не затирается. {ex.Message}";
                return Unread();
            }
            try { return JsonSerializer.Deserialize<AppSettings>(text, Json) ?? new(); }
            catch (JsonException ex)
            {
                // битый (опечатка при правке руками) — в сторону, как tickets.json: дефолты ниже иначе затёрли бы его
                // вместе с адресом, логином и паролем
                var aside = $"{path}.corrupt-{DateTime.Now:yyyyMMdd-HHmmss}";
                try { File.Move(path, aside, overwrite: true); }
                catch
                {
                    problem = $"settings.json испорчен — пока настройки по умолчанию, файл не затирается. {ex.Message}";
                    return Unread();
                }
                problem = $"settings.json испорчен — настройки сброшены, старый файл: {Path.GetFileName(aside)}. {ex.Message}";
            }
            catch (Exception ex)   // не разбор, а что-то ещё — не повод не запуститься
            {
                problem = $"settings.json не прочитан — пока настройки по умолчанию, файл не затирается. {ex.Message}";
                return Unread();
            }
        }
        var s = new AppSettings();
        try { s.Save(dir); } catch { }
        return s;
    }

    /// <summary>Антивирус или синхронизация держат файл в момент запуска — подождём немного, а не сбросим настройки.</summary>
    private static string ReadText(string path)
    {
        for (var attempt = 1; ; attempt++)
            try { return File.ReadAllText(path); }
            catch (IOException) when (attempt < 3) { Thread.Sleep(200); }
    }

    /// <summary>Через временный файл и замену, как tickets.json: settings.json пишет и автообновление, а сбой посреди
    /// записи оставил бы обрезанный файл — Load молча взял бы дефолты, и адрес, логин и пароль пропали бы.</summary>
    public void Save(string dir)
    {
        Directory.CreateDirectory(dir);
        var path = PathFor(dir);
        if (_unread && File.Exists(path)) File.Move(path, $"{path}.unread-{DateTime.Now:yyyyMMdd-HHmmss}", overwrite: true);
        _unread = false;
        File.WriteAllText(path + ".tmp", JsonSerializer.Serialize(this, Json));
        File.Move(path + ".tmp", path, overwrite: true);
    }

    [Conditional("DEBUG")]
    internal static void SelfCheck()
    {
        var dir = Path.Combine(Path.GetTempPath(), $"tb-selfcheck-{Guid.NewGuid():N}");
        Directory.CreateDirectory(dir);
        try
        {
            // битый файл не затирается дефолтами: уходит в .corrupt-…, на его месте — файл с дефолтами
            File.WriteAllText(PathFor(dir), "{ \"IntraserviceBaseUrl\": \"https://hd\", ");
            var s = Load(dir, out var problem);
            Debug.Assert(s.IntraserviceBaseUrl == "" && problem.Contains("corrupt-")
                && Directory.GetFiles(dir, "settings.json.corrupt-*").Length == 1);
            Debug.Assert(Load(dir, out problem).AutoSyncSkipIds is null && problem == "");   // и файл с дефолтами читается

            // правка руками: лишняя запятая и комментарий — не порча
            File.WriteAllText(PathFor(dir), "{\n  // мой сервер\n  \"IntraserviceBaseUrl\": \"https://hd\",\n  \"WipLimit\": 7,\n}");
            Debug.Assert(Load(dir, out problem) is { IntraserviceBaseUrl: "https://hd", WipLimit: 7 } && problem == "");

            // запись через временный файл: читается обратно, временного не остаётся
            s.IntraserviceBaseUrl = "https://hd";
            s.AutoSyncSkipIds = new[] { 5 };
            s.LastSearch = new SearchFilter(Words: "принтер", Executor: "максимов", Status: SearchStatus.One, StatusId: 29, ServiceId: 844,
                ChangedFrom: "01.01.2026", SavedFilterId: 45, IncludeArchived: false, Limit: 50, ObserverMine: true, Observer: "петров");
            s.KnowledgeDir = @"D:\База\Заявки";
            s.KnowledgeAttachments = AttachmentScope.All;
            (s.AutoExportReach, s.AutoExportMarkReach) = (ExportReach.Closed, ExportReach.All);
            s.AllowStatusWrite = true;
            s.StatusOnMove = new() { [TicketStatus.Done] = new(29, "Выполнена"), [TicketStatus.Waiting] = new(46, "Ожидание") };
            s.Save(dir);
            var back = Load(dir, out problem);
            Debug.Assert(back.IntraserviceBaseUrl == "https://hd" && back.AutoSyncSkipIds is [5] && !File.Exists(PathFor(dir) + ".tmp"));
            // условия поиска и папка читаются обратно как были; статус в файле — словом, а не числом; без поля — значения по умолчанию
            Debug.Assert(back.LastSearch == s.LastSearch && back.KnowledgeDir == s.KnowledgeDir
                && File.ReadAllText(PathFor(dir)).Contains("\"Status\": \"One\""));
            // вложения: словом в файле; без поля — моих заявок
            Debug.Assert(back.KnowledgeAttachments == AttachmentScope.All && File.ReadAllText(PathFor(dir)).Contains("\"KnowledgeAttachments\": \"All\"")
                && new AppSettings().KnowledgeAttachments == AttachmentScope.Mine);
            // охват автовыгрузки (0.22.0): словом в файле; без поля — мои закрытые; охват отметки — туда и обратно, без поля — нет
            Debug.Assert(back.AutoExportReach == ExportReach.Closed && back.AutoExportMarkReach == ExportReach.All
                && File.ReadAllText(PathFor(dir)).Contains("\"AutoExportReach\": \"Closed\"")
                && new AppSettings() is { AutoExportReach: ExportReach.Mine, AutoExportMarkReach: null }, "охват автовыгрузки");
            // статусы колонок (0.25.0): колонка — словом, статус — номером и названием; без поля — выключено и ничего
            Debug.Assert(back.AllowStatusWrite && back.StatusOnMove is { Count: 2 } onMove && onMove[TicketStatus.Done] == new StatusRef(29, "Выполнена")
                && onMove[TicketStatus.Waiting] == new StatusRef(46, "Ожидание") && File.ReadAllText(PathFor(dir)).Contains("\"Done\": {")
                && new AppSettings() is { AllowStatusWrite: false, StatusOnMove: null }, "статусы колонок");
            File.WriteAllText(PathFor(dir), "{\"LastSearch\": {\"Words\": \"vpn\"}, \"LastExport\": {\"Mine\": true, \"Days\": 365}}");
            Debug.Assert(Load(dir, out problem).LastSearch == new SearchFilter(Words: "vpn") && problem == "");   // старый LastExport — мимо
            Debug.Assert(new AppSettings().KnowledgePath("/data") == Path.Combine("/data", "knowledge") && back.KnowledgePath("/data") == s.KnowledgeDir);
        }
        finally { Directory.Delete(dir, recursive: true); }
    }
}
