using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;
using TicketBoard.Models;

namespace TicketBoard.Services;

/// <summary>Хранит заявки в tickets.json рядом с exe: атомарная запись + ежедневный бэкап.</summary>
public sealed class TicketStore
{
    private static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        Converters = { new JsonStringEnumConverter() }
    };

    public string DataDir { get; }
    public string FilePath => Path.Combine(DataDir, "tickets.json");
    public string BackupDir => Path.Combine(DataDir, "backups");

    public TicketStore(string dataDir)
    {
        DataDir = dataDir;
        Directory.CreateDirectory(DataDir);
    }

    public List<Ticket> Load()
    {
        // вместо файла папка: «файла нет» это не значит — иначе пустая доска затёрла бы дело при первой записи
        if (Directory.Exists(FilePath)) throw new IOException("tickets.json — папка, а не файл: " + FilePath);
        if (!File.Exists(FilePath)) return new();
        try
        {
            return JsonSerializer.Deserialize<List<Ticket>>(ReadText(), Json) ?? new();
        }
        catch (JsonException)
        {
            // Битый файл откладываем в сторону, не затираем — чтобы можно было восстановить руками.
            try { File.Move(FilePath, FilePath + $".corrupt-{DateTime.Now:yyyyMMdd-HHmmss}", overwrite: true); }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { throw Unreadable(ex); }
            return new();
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { throw Unreadable(ex); }
    }

    /// <summary>Чтение файла — шов самопроверки: под root на Linux права не запретить, а «нет доступа» (UnauthorizedAccess)
    /// должно дойти до App.OnStartup тем же IOException, что и «занят».</summary>
    internal static Func<string, string> ReadFile { get; set; } = File.ReadAllText;

    /// <summary>Антивирус или синхронизация держат файл в момент запуска — подождём немного (как AppSettings).</summary>
    private string ReadText()
    {
        for (var attempt = 1; ; attempt++)
            try { return ReadFile(FilePath); }
            catch (IOException) when (attempt < 3) { Thread.Sleep(200); }
    }

    // причина с именем файла: App.OnStartup покажет её и закроется, а не оставит процесс без окна
    private IOException Unreadable(Exception ex) => new($"tickets.json не прочитан: {ex.Message}", ex);

    public void Save(IReadOnlyCollection<Ticket> tickets)
    {
        Directory.CreateDirectory(DataDir);
        BackupOncePerDay();

        var tmp = FilePath + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(tickets, Json));
        File.Move(tmp, FilePath, overwrite: true);
    }

    private void BackupOncePerDay()
    {
        if (!File.Exists(FilePath)) return;
        Directory.CreateDirectory(BackupDir);
        var today = Path.Combine(BackupDir, $"tickets-{DateTime.Now:yyyy-MM-dd}.json");
        if (File.Exists(today)) return;
        File.Copy(FilePath, today);

        // держим последние 30 бэкапов
        foreach (var old in Directory.GetFiles(BackupDir, "tickets-*.json").OrderByDescending(f => f).Skip(30))
            try { File.Delete(old); } catch { }
    }
}
