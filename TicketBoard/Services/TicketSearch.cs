using System.Diagnostics;
using System.Globalization;

namespace TicketBoard.Services;

/// <summary>Какие заявки по статусу: любые; закрытые (в них решение) и открытые — по признакам статусов сервера и
/// ClosedStatusNames, как у импорта и F5; или один конкретный статус (SearchFilter.StatusId).</summary>
public enum SearchStatus { Any, Closed, Open, One }

/// <summary>Условия окна поиска так, как их видит человек; последние запоминаются в settings.json. Words — слова для поиска
/// Интрасервиса (в полях заявки и во всех её комментариях). Mine — исполнитель я; Executor, Creator, Observer — часть имени
/// сотрудника (ищется по справочнику сотрудников), вместе с Mine исполнитель — любой из них; ObserverMine и Observer — так же
/// для наблюдателя. ServiceId, TypeId — 0 это «любой»;
/// WithChildren — сервис вместе с вложенными. Даты — «дд.мм.гггг» как набраны, пусто — не задана, период включает оба дня
/// целиком. SavedFilterId — сохранённый фильтр веб-интерфейса, 0 — без него. IncludeArchived — и заявки архивных и
/// неактуальных сервисов. Limit — не больше стольких заявок при выгрузке найденного в файлы.</summary>
public sealed record SearchFilter(
    string Words = "", bool Mine = false, string Executor = "", string Creator = "",
    SearchStatus Status = SearchStatus.Any, int StatusId = 0,
    int ServiceId = 0, bool WithChildren = true, int TypeId = 0,
    string CreatedFrom = "", string CreatedTo = "", string ChangedFrom = "", string ChangedTo = "",
    string ClosedFrom = "", string ClosedTo = "",
    int SavedFilterId = 0, bool IncludeArchived = true, int Limit = 500, bool ObserverMine = false, string Observer = "");

/// <summary>Условия, превращённые в запрос к API (Query), и пояснения для человека (Notes): кто нашёлся по имени.</summary>
public sealed record ResolvedSearch(TaskQuery Query, IReadOnlyList<string> Notes);

/// <summary>От условий окна к запросу: «я» — номер из api/user, имена — номера из справочника сотрудников, «закрытые» —
/// номера статусов, сервис с вложенными — номера по Path, даты текстом — период. Одно правило и для списка, и для выгрузки.</summary>
public static class TicketSearch
{
    /// <summary>Сколько сотрудников может подойти под одно имя, чтобы искать по всем сразу; больше — имя надо уточнить.</summary>
    public const int MaxUsersPerName = 10;

    /// <summary>Слова короче — слишком много совпадений: сервер ищет по всем комментариям всех заявок.</summary>
    public const int MinWordsLength = 3;

    private static readonly string[] DateFormats = { "dd.MM.yyyy", "d.M.yyyy", "dd.MM.yy", "yyyy-MM-dd" };

    /// <summary>Запрос по условиям; ошибка (не пуста) — понятный текст для окна, запрос не получен. Дешёвые проверки — до
    /// первого обращения к серверу. statuses и services — справочники, уже загруженные окном.</summary>
    public static async Task<(ResolvedSearch? Resolved, string Error)> ResolveAsync(HttpIntraserviceClient client, SearchFilter f,
        IReadOnlyList<IntraserviceStatus> statuses, IReadOnlyList<IntraserviceRef> services, IReadOnlySet<string> closedNames,
        CancellationToken ct)
    {
        var words = (f.Words ?? "").Trim();
        if (words.Length is > 0 and < MinWordsLength) return (null, $"Слова — минимум {MinWordsLength} символа");
        // «Не больше, заявок» к поиску не относится — это потолок выгрузки в файлы; его проверяет выгрузка, а не поиск

        var (created, error) = ParseSpan(f.CreatedFrom, f.CreatedTo, "Создана");
        if (error.Length > 0) return (null, error);
        (var changed, error) = ParseSpan(f.ChangedFrom, f.ChangedTo, "Изменена");
        if (error.Length > 0) return (null, error);
        (var closed, error) = ParseSpan(f.ClosedFrom, f.ClosedTo, "Закрыта");
        if (error.Length > 0) return (null, error);

        List<int>? statusIds = null;
        if (f.Status == SearchStatus.One)
        {
            if (f.StatusId <= 0) return (null, "Выберите статус");
            statusIds = new() { f.StatusId };
        }
        else if (f.Status is SearchStatus.Closed or SearchStatus.Open)
        {
            if (statuses.Count == 0) return (null, "Список статусов не загрузился — «закрытые» и «открытые» определить нечем; выберите статус «Любой»");
            var wantClosed = f.Status == SearchStatus.Closed;
            statusIds = statuses.Where(s => s.ClosedBy(closedNames) == wantClosed).Select(s => s.Id).ToList();
            if (statusIds.Count == 0)
                return (null, wantClosed ? "Сервер не назвал ни одного закрытого статуса" : "Все статусы считаются закрытыми — проверьте ClosedStatusNames в settings.json");
        }

        List<int>? serviceIds = null;
        if (f.ServiceId > 0) serviceIds = f.WithChildren ? ServiceWithChildren(services, f.ServiceId) : new() { f.ServiceId };

        // условия без людей: по ним ищется человек среди заявок, когда справочник сотрудников закрыт
        var rest = new TaskQuery(StatusIds: statusIds, Search: words.Length > 0 ? words : null, ServiceIds: serviceIds,
            TypeIds: f.TypeId > 0 ? new[] { f.TypeId } : null, Created: created, Changed: changed, Closed: closed,
            FilterId: f.SavedFilterId > 0 ? f.SavedFilterId : null, IncludeArchived: f.IncludeArchived);
        var notes = new List<string>();
        var executors = new List<int>();
        var observers = new List<int>();
        if (f.Mine || f.ObserverMine)
        {
            var (me, meError) = await client.GetCurrentUserAsync(ct);
            if (me is null) return (null, meError);
            if (f.Mine) executors.Add(me.Id);
            if (f.ObserverMine) observers.Add(me.Id);
        }
        if (!string.IsNullOrWhiteSpace(f.Executor))
        {
            var (ids, peopleError) = await FindPeopleAsync(client, f.Executor.Trim(), "Исполнитель", rest, notes, ct);
            if (peopleError.Length > 0) return (null, peopleError);
            executors.AddRange(ids);
        }
        List<int>? creators = null;
        if (!string.IsNullOrWhiteSpace(f.Creator))
        {
            var (ids, peopleError) = await FindPeopleAsync(client, f.Creator.Trim(), "Заявитель", rest, notes, ct);
            if (peopleError.Length > 0) return (null, peopleError);
            creators = ids;
        }
        if (!string.IsNullOrWhiteSpace(f.Observer))
        {
            var (ids, peopleError) = await FindPeopleAsync(client, f.Observer.Trim(), "Наблюдатель", rest, notes, ct);
            if (peopleError.Length > 0) return (null, peopleError);
            observers.AddRange(ids);
        }

        var query = new TaskQuery(
            ExecutorIds: executors.Count > 0 ? executors.Distinct().ToList() : null, StatusIds: statusIds,
            Search: words.Length > 0 ? words : null, CreatorIds: creators, ServiceIds: serviceIds,
            TypeIds: f.TypeId > 0 ? new[] { f.TypeId } : null, Created: created, Changed: changed, Closed: closed,
            FilterId: f.SavedFilterId > 0 ? f.SavedFilterId : null, IncludeArchived: f.IncludeArchived,
            ObserverIds: observers.Count > 0 ? observers.Distinct().ToList() : null);
        // у исполнителя «Я» стоит по умолчанию, а условия — по «И»: вместе с наблюдателем это только мои заявки с ним — не все его
        if (f.Mine && f.ObserverMine)
            notes.Add("«Я» и у исполнителя, и у наблюдателя — это заявки, где вы и то и другое; все, где вы наблюдатель, — без «Я» у исполнителя");
        else if (f.Mine && !string.IsNullOrWhiteSpace(f.Observer))
            notes.Add($"«Я» у исполнителя и наблюдатель «{f.Observer.Trim()}» — это только ваши заявки с этим наблюдателем; все заявки этого наблюдателя — без «Я» у исполнителя");
        // ничего не выбрано — это не «пусто», а все заявки; выгрузка всех (Limit 0) так и задаётся
        if (query.IsUnrestricted) notes.Add("Условий нет: ищу среди всех заявок, которые видит ваша учётная запись");
        return (new(query, notes), "");
    }

    /// <summary>Номера сотрудников, чьё имя (логин, почта…) содержит text. Никого или слишком много — ошибка: молча искать
    /// «по всем Ивановым» или «ни по кому» значило бы показать не то, что просили. Справочник закрыт (401, 403 — так сервер
    /// отказывает) — человек ищется среди людей последних заявок по остальным условиям (rest, без людей).</summary>
    private static async Task<(List<int> Ids, string Error)> FindPeopleAsync(HttpIntraserviceClient client, string text, string label,
        TaskQuery rest, List<string> notes, CancellationToken ct)
    {
        var (users, total, error) = await client.FindUsersAsync(text, MaxUsersPerName, ct);
        // 401 и 403 — отказ справочника (живой сервер: 401); 500 — сбой, а не отказ: ошибка как раньше, повтор поможет
        if (error.Length > 0 && HttpIntraserviceClient.HttpCode(error) is 401 or 403)
            return await FindPeopleInTasksAsync(client, text, label, rest, notes, HttpIntraserviceClient.HttpCode(error)!.Value, ct);
        if (error.Length > 0) return (new(), $"{label} «{text}»: не удалось найти сотрудника\n{error}");
        if (users.Count == 0) return (new(), $"{label} «{text}»: такого сотрудника не нашёл — достаточно части фамилии, но верной");
        if (users.Count > MaxUsersPerName || total > MaxUsersPerName)
            return (new(), $"{label} «{text}»: подходит больше {MaxUsersPerName} сотрудников — уточните");
        notes.Add(users.Count == 1 ? $"{label}: {users[0].Name}"
            : $"{label} «{text}»: подошли {users.Count} — {string.Join(", ", users.Select(u => u.Name))}");
        return (users.Select(u => u.Id).ToList(), "");
    }

    private static async Task<(List<int> Ids, string Error)> FindPeopleInTasksAsync(HttpIntraserviceClient client, string text, string label,
        TaskQuery rest, List<string> notes, int code, CancellationToken ct)
    {
        const string closed = "(справочник сотрудников закрыт)";
        var (rows, more, ticketsError) = await client.GetTaskPeopleAsync(rest, ct);
        if (ticketsError.Length > 0)
            return (new(), $"{label} «{text}»: не удалось найти сотрудника — справочник сотрудников не отдали (HTTP {code}), а заявки не прочитались:\n{ticketsError}");
        // номер — один человек, а имён у него в заявках бывает несколько («Иванов И.», «Иванов Иван»): берём самое полное
        var found = PeopleOf(rows).Where(p => NameMatches(text, p.Name)).GroupBy(p => p.Id)
            .Select(g => (Id: g.Key, Name: g.Aggregate((best, p) => p.Name.Length > best.Name.Length ? p : best).Name)).ToList();
        if (found.Count == 0)
            return (new(), $"{label} «{text}»: справочник сотрудников вашей учётной записи закрыт (HTTP {code}), " + (more
                ? $"а в последних заявках по остальным условиям (просмотрено: {rows.Count}) такого нет — сузьте условия (сервис, период) или задайте его сохранённым фильтром Интрасервиса"
                : $"а во всех заявках по остальным условиям (их {rows.Count}) такого нет — проверьте фамилию или задайте его сохранённым фильтром Интрасервиса"));
        if (found.Count > MaxUsersPerName)
            return (new(), $"{label} «{text}»: подходит больше {MaxUsersPerName} сотрудников — уточните");
        notes.Add(found.Count == 1 ? $"{label}: {found[0].Name} (по заявкам — справочник сотрудников закрыт)"
            : $"{label} «{text}»: по заявкам подошли {found.Count} — {string.Join(", ", found.Select(u => u.Name))} {closed}");
        return (found.Select(u => u.Id).ToList(), "");
    }

    /// <summary>Сервис и все вложенные в него: у вложенного в Path («840|844|») есть номер этого сервиса. Так условие
    /// «сервис» не зависит от того, берёт ли сервер вложенные сам.</summary>
    internal static List<int> ServiceWithChildren(IReadOnlyList<IntraserviceRef> services, int id)
    {
        var ids = new List<int> { id };
        foreach (var s in services)
            if (s.Id != id && s.Path is { Length: > 0 } path && ("|" + path).Contains($"|{id}|")) ids.Add(s.Id);
        return ids;
    }

    /// <summary>Сервисы по части названия: каждое слово text — часть цепочки «названия родителей из списка, затем своё».
    /// Matched — номера подошедших; Shown — они же и (в полном списке) их родители из списка, в порядке списка. Пусто — всё как есть.
    /// «ё» и «е» не различаются.</summary>
    internal static (List<IntraserviceRef> Shown, List<int> Matched) FilterServices(IReadOnlyList<IntraserviceRef> services, string? text, bool partial)
    {
        var words = (text ?? "").Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).Select(Fold).ToList();
        if (words.Count == 0) return (services.ToList(), new());
        var byId = new Dictionary<int, IntraserviceRef>();
        foreach (var s in services) byId.TryAdd(s.Id, s);
        // номера пути без своего: при повторе номера в списке «свой» был бы родителем другой строки с тем же номером
        List<int> Ancestors(IntraserviceRef s) => (s.Path ?? "").Split('|').Select(p => int.TryParse(p.Trim(), out var id) ? id : 0)
            .Where(id => id > 0 && id != s.Id).Distinct().ToList();
        var matched = new List<int>();
        var wanted = new HashSet<int>();
        foreach (var s in services)
        {
            var parents = Ancestors(s).Where(byId.ContainsKey).ToList();
            var chain = Fold(string.Join(" ", parents.Select(id => byId[id].Name).Append(s.Name)));
            if (!words.All(w => chain.Contains(w, StringComparison.OrdinalIgnoreCase))) continue;
            matched.Add(s.Id);
            wanted.Add(s.Id);
            if (!partial) wanted.UnionWith(parents);
        }
        var seen = new HashSet<int>();
        return (services.Where(s => wanted.Contains(s.Id) && seen.Add(s.Id)).ToList(), matched);
    }

    private static string Fold(string s) => s.Replace('ё', 'е').Replace('Ё', 'Е');

    /// <summary>Набранное имя подходит имени из заявки («Иванов И. И.»): слова по местам. Инициал (одна буква) подходит слову
    /// запроса на эту букву; одна буква запроса — началу слова имени; последнее слово запроса — началу слова имени; остальные
    /// слова должны совпасть целиком («Иванов Иван» не подходит «Иванова И.»). Буква — одна единица UTF-16 (Length).</summary>
    internal static bool NameMatches(string typed, string name)
    {
        static string[] Tokens(string s) => Fold(s).Split(new[] { ' ', '\t', '\r', '\n', '.' }, StringSplitOptions.RemoveEmptyEntries);
        var t = Tokens(typed);
        var n = Tokens(name);
        if (t.Length == 0 || t.Length > n.Length) return false;
        for (var i = 0; i < t.Length; i++)
        {
            // инициал имени — не на месте фамилии: «Иванов» не «И. Петров»
            var ok = i > 0 && n[i].Length == 1 ? t[i].StartsWith(n[i], StringComparison.OrdinalIgnoreCase)
                : t[i].Length == 1 || i == t.Length - 1 ? n[i].StartsWith(t[i], StringComparison.OrdinalIgnoreCase)
                : string.Equals(n[i], t[i], StringComparison.OrdinalIgnoreCase);
            if (!ok) return false;
        }
        return true;
    }

    /// <summary>Пары «номер — имя» из строк заявок: инициатор, исполнители, наблюдатели. Список имён («а, б») стоит рядом со
    /// списком номеров по месту — только когда их поровну; иначе этой роли в строке нет. Без повторов, в порядке появления.</summary>
    internal static List<(int Id, string Name)> PeopleOf(IEnumerable<IntraserviceFound> rows)
    {
        var people = new List<(int Id, string Name)>();
        void Add(int id, string name)
        {
            if (!people.Contains((id, name))) people.Add((id, name));
        }
        foreach (var row in rows)
        {
            if (row.CreatorId is { } creatorId && !string.IsNullOrWhiteSpace(row.Creator)) Add(creatorId, row.Creator.Trim());
            foreach (var (names, ids) in new[] { (row.Executors, row.ExecutorIds), (row.Observers, row.ObserverIds) })
            {
                if (string.IsNullOrWhiteSpace(names) || ids is null) continue;
                // ponytail: имена и номера в паре — по месту; порядок Executors и ExecutorIds при двух и больше людях на живом сервере не
                // видели — при расхождении в примечании будет верное имя, а искать станут по номеру другого
                var list = names.Split(',').Select(x => x.Trim()).ToList();
                if (list.Count != ids.Count) continue;
                for (var i = 0; i < ids.Count; i++) Add(ids[i], list[i]);
            }
        }
        return people;
    }

    /// <summary>Название сервиса для списка выбора: вложенные — со сдвигом по глубине, архивные — с пометкой.</summary>
    public static string ServiceLabel(IntraserviceRef s)
    {
        var depth = s.Path is { Length: > 0 } path ? path.Split('|', StringSplitOptions.RemoveEmptyEntries).Length - 1 : 0;
        return new string(' ', Math.Max(0, depth) * 3) + (s.IsArchive ? "(архив) " : "") + s.Name;
    }

    /// <summary>Период из двух дат «дд.мм.гггг» (пусто — граница не задана): с начала первого дня до начала дня после
    /// последнего. Граница «по» уходит серверу как «меньше или равна» (док., стр. 18): с 23:59 теряется последняя минута
    /// дня, с полуночью следующего дня лишь заявка ровно в 00:00:00 попадёт лишней — это куда реже.</summary>
    internal static (DateSpan Span, string Error) ParseSpan(string? from, string? to, string label)
    {
        if (!TryDate(from, out var a)) return (default, $"{label}: дата «{from!.Trim()}» не понятна — нужно дд.мм.гггг, год 2000–2100");
        if (!TryDate(to, out var b)) return (default, $"{label}: дата «{to!.Trim()}» не понятна — нужно дд.мм.гггг, год 2000–2100");
        if (a is { } start && b is { } end && start > end) return (default, $"{label}: начало периода позже его конца");
        return (new(a?.Date, b?.Date.AddDays(1)), "");
    }

    /// <summary>Пусто — подходит (даты нет); непусто — только если читается как дата и год разумный: у краёв диапазона
    /// DateTime арифметика с днём (граница «по» — следующая полночь, допуск в сутки) бросала бы исключение.</summary>
    private static bool TryDate(string? text, out DateTime? date)
    {
        date = null;
        if (string.IsNullOrWhiteSpace(text)) return true;
        if (!DateTime.TryParseExact(text.Trim(), DateFormats, CultureInfo.InvariantCulture, DateTimeStyles.None, out var d)
            || d.Year is < 2000 or > 2100) return false;
        date = d;
        return true;
    }

    [Conditional("DEBUG")]
    internal static void SelfCheck()
    {
        // даты: период с начала первого дня до начала следующего за последним; пусто — не задано; разные записи одной даты
        var (span, spanError) = ParseSpan("01.02.2026", "28.2.2026", "Создана");
        Debug.Assert(spanError == "" && span.From == new DateTime(2026, 2, 1) && span.To == new DateTime(2026, 3, 1));
        Debug.Assert(ParseSpan(" ", null, "Создана") is { Span.IsEmpty: true, Error: "" });
        Debug.Assert(ParseSpan("", "2026-03-05", "Создана").Span is { From: null, To: { } t } && t == new DateTime(2026, 3, 6));
        Debug.Assert(ParseSpan("31.02.2026", "", "Закрыта").Error.StartsWith("Закрыта: дата «31.02.2026»"));   // такого дня нет
        Debug.Assert(ParseSpan("01.03.2026", "01.02.2026", "Изменена").Error.Contains("позже"));
        // края диапазона DateTime: арифметика с днём там бросает исключение — такие даты просто не принимаются
        Debug.Assert(ParseSpan("", "31.12.9999", "Создана").Error.Contains("не понятна") && ParseSpan("01.01.0001", "", "Создана").Error.Contains("не понятна"));
        Debug.Assert(ParseSpan("01.01.2000", "31.12.2100", "Создана").Error == "");
        Debug.Assert(ParseSpan("05.03.2026", "05.03.2026", "Изменена").Error == "");   // один день — тоже период

        // сервис с вложенными — по Path; соседний номер с общей цифрой не подходит; архивный и глубокий — в списке выбора
        var tree = new IntraserviceRef[]
        {
            new(840, "ТСД", "840|"), new(844, "Приложение на ТСД", "840|844|"), new(850, "Mobile Mark", "840|844|850|"),
            new(84, "Другой", "84|"), new(9, "Почта", "9|", IsArchive: true),
        };
        Debug.Assert(ServiceWithChildren(tree, 840).SequenceEqual(new[] { 840, 844, 850 }));
        Debug.Assert(ServiceWithChildren(tree, 844).SequenceEqual(new[] { 844, 850 }) && ServiceWithChildren(tree, 84).SequenceEqual(new[] { 84 }));
        Debug.Assert(ServiceLabel(tree[2]) == "      Mobile Mark" && ServiceLabel(tree[4]) == "(архив) Почта" && ServiceLabel(new(1, "Без пути")) == "Без пути");

        // живое: «я», имена по справочнику сотрудников, статусы, сервис — и то, что в итоге уходит серверу
        var asked = new List<string>();
        var (listener, port) = FakeIntraservice.Start(target =>
        {
            asked.Add(target);
            if (target.StartsWith("/api/user?getcurrentuserinfo=true")) return (200, """{"Id":7,"Name":"Я Сам"}""");
            if (target.StartsWith("/api/user?")) return FakeUsers(target);
            return (200, """{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}""");
        });
        try
        {
            var client = new HttpIntraserviceClient($"http://127.0.0.1:{port}", "u", "p");
            var statuses = new IntraserviceStatus[] { new(31, "Открыта", false, false), new(29, "Выполнена", true, false), new(30, "Закрыта", false, false) };
            var closedNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { "Закрыта" };
            (ResolvedSearch? Resolved, string Error) Resolve(SearchFilter f) =>
                ResolveAsync(client, f, statuses, tree, closedNames, CancellationToken.None).GetAwaiter().GetResult();

            // всё сразу: я и ещё Максимов — исполнители (я не задваиваюсь), заявитель по двум Ивановым, закрытые, сервис с вложенными
            var all = Resolve(new(Words: " принтер ", Mine: true, Executor: "максимов", Creator: "иванов", Status: SearchStatus.Closed,
                ServiceId: 840, TypeId: 1009, CreatedFrom: "01.01.2026", ChangedTo: "31.12.2026", SavedFilterId: 45, Limit: 100));
            Debug.Assert(all.Error == "" && all.Resolved is not null);
            var r = all.Resolved!;
            Debug.Assert(r.Query.ExecutorIds!.SequenceEqual(new[] { 7, 38472 }) && r.Query.CreatorIds!.SequenceEqual(new[] { 5, 6 })
                && r.Query.StatusIds!.SequenceEqual(new[] { 29, 30 }) && r.Query.ServiceIds!.SequenceEqual(new[] { 840, 844, 850 })
                && r.Query.TypeIds!.SequenceEqual(new[] { 1009 }) && r.Query.Search == "принтер" && r.Query.FilterId == 45
                && r.Query.Created.From == new DateTime(2026, 1, 1) && r.Query.Changed.To == new DateTime(2027, 1, 1));
            Debug.Assert(r.Notes.SequenceEqual(new[] { "Исполнитель: Максимов М. С.", "Заявитель «иванов»: подошли 2 — Иванов А., Иванов Б." }));
            // и это уходит серверу как есть: списком заявок через тот же адрес, что и у окна поиска
            client.GetTasksAsync(r.Query, 1, detailed: true).GetAwaiter().GetResult();
            Debug.Assert(asked[^1].Contains("ExecutorIds=7,38472&StatusIds=29,30&CreatorIds=5,6&ServiceIds=840,844,850&TypeIds=1009&search=")
                && asked[^1].Contains("&CreatedMoreThan=2026-01-01%2000%3A00&ChangedLessThan=2027-01-01%2000%3A00&filterid=45&")
                && asked[^1].Contains("&include=status,service&sort=") && !asked[^1].Contains("count="));   // count=all живой сервер не принимает
            // 0.21.0: наблюдатель — «я» и часть фамилии, как у исполнителя; уходит серверу фильтром ObserverIds
            var watch = Resolve(new(ObserverMine: true, Observer: "максимов"));
            Debug.Assert(watch is { Error: "", Resolved.Query: { ExecutorIds: null, ObserverIds: { } watchers } } && watchers.SequenceEqual(new[] { 7, 38472 })
                && watch.Resolved!.Notes.SequenceEqual(new[] { "Наблюдатель: Максимов М. С." }), watch.Error);
            Debug.Assert(Resolve(new(ObserverMine: true)).Resolved!.Query.ObserverIds!.SequenceEqual(new[] { 7 })
                && Resolve(new(Mine: true, ObserverMine: true)).Resolved!.Query is { ExecutorIds: { } both, ObserverIds: { } meToo }
                && both.SequenceEqual(new[] { 7 }) && meToo.SequenceEqual(new[] { 7 }));
            Debug.Assert(Resolve(new(Observer: "никого")).Error.StartsWith("Наблюдатель «никого»: такого сотрудника не нашёл"));
            // оба «Я» (у исполнителя «Я» стоит по умолчанию) — это заявки, где вы и то и другое: сказано над списком
            Debug.Assert(Resolve(new(Mine: true, ObserverMine: true)).Resolved!.Notes.Any(n => n.StartsWith("«Я» и у исполнителя, и у наблюдателя"))
                && Resolve(new(ObserverMine: true)).Resolved!.Notes.Count == 0 && Resolve(new(Mine: true)).Resolved!.Notes.Count == 0);
            // «Я» у исполнителя и наблюдатель по фамилии — тоже «И»: только мои заявки с этим наблюдателем (ревью 0.22.0, круг 2)
            Debug.Assert(Resolve(new(Mine: true, Observer: "максимов")).Resolved!.Notes.Any(n => n.StartsWith("«Я» у исполнителя и наблюдатель «максимов»"))
                && !Resolve(new(Observer: "максимов")).Resolved!.Notes.Any(n => n.StartsWith("«Я» у исполнителя"))
                && Resolve(new(Mine: true, ObserverMine: true, Observer: "максимов")).Resolved!.Notes.Count(n => n.StartsWith("«Я»")) == 1,
                string.Join(" | ", Resolve(new(Mine: true, Observer: "максимов")).Resolved!.Notes));
            client.GetTasksAsync(watch.Resolved!.Query, 1).GetAwaiter().GetResult();
            Debug.Assert(asked[^1].Contains("ObserverIds=7,38472&"), asked[^1]);
            // без условий — запрос без условий (последние заявки), «я» и сотрудников не ищем
            asked.Clear();
            Debug.Assert(Resolve(new()) is { Error: "", Resolved.Query: { ExecutorIds: null, StatusIds: null, Search: null, ServiceIds: null } } && asked.Count == 0);
            // и об этом сказано: «ничего не выбрано» — не пусто, а все заявки учётной записи (с них начинается выгрузка всех)
            Debug.Assert(Resolve(new()).Resolved!.Notes is [var everything] && everything.StartsWith("Условий нет"));
            Debug.Assert(Resolve(new(Limit: 0, IncludeArchived: false)).Resolved!.Notes.Count == 1 && Resolve(new(Words: "принтер")).Resolved!.Notes.Count == 0);
            Debug.Assert(Resolve(new(Status: SearchStatus.Closed)).Resolved!.Notes.Count == 0 && Resolve(new(SavedFilterId: 45)).Resolved!.Notes.Count == 0);

            // ошибки понятны и приходят до запроса заявок: короткие слова, нет такого сотрудника, слишком много, не тот статус
            Debug.Assert(Resolve(new(Words: "аб")).Error.Contains("минимум 3"));
            Debug.Assert(Resolve(new(Creator: "никого")).Error.StartsWith("Заявитель «никого»: такого сотрудника не нашёл"));
            Debug.Assert(Resolve(new(Executor: "много")).Error.Contains("больше 10 сотрудников"));
            Debug.Assert(Resolve(new(Status: SearchStatus.One)).Error == "Выберите статус");
            Debug.Assert(Resolve(new(Limit: 0)) is { Error: "", Resolved: not null });   // потолок выгрузки поиску не мешает
            Debug.Assert(Resolve(new(ChangedFrom: "вчера")).Error.StartsWith("Изменена: дата «вчера»"));
            Debug.Assert(ResolveAsync(client, new(Status: SearchStatus.Open), Array.Empty<IntraserviceStatus>(), tree, closedNames, CancellationToken.None)
                .GetAwaiter().GetResult().Error.Contains("не загрузился"));
            // открытые — те, что не закрыты ни признаком сервера, ни списком из настроек
            Debug.Assert(Resolve(new(Status: SearchStatus.Open)).Resolved!.Query.StatusIds!.SequenceEqual(new[] { 31 }));
            Debug.Assert(Resolve(new(Status: SearchStatus.One, StatusId: 31)).Resolved!.Query.StatusIds!.SequenceEqual(new[] { 31 }));
        }
        finally { listener.Stop(); }
        ServiceFilterSelfCheck();
        NameMatchSelfCheck();
        PeopleOfSelfCheck();
        PeopleFallbackSelfCheck();
        Debug.Assert(Fails.Total == 0, $"поиск: не прошло проверок — {Fails.Total} (список выше)");
    }

    /// <summary>Сборщик провалов: одна упавшая проверка не прячет следующие (Debug.Assert уронил бы процесс на первой).</summary>
    private sealed class Fails(string area)
    {
        /// <summary>Сколько проверок не прошло во всех группах — одним утверждением в конце SelfCheck, чтобы группы шли независимо.</summary>
        public static int Total { get; private set; }
        private readonly List<string> _list = new();
        public void Ok(bool cond, string what, Func<string>? details = null)
        {
            if (!cond) _list.Add(what + (details is null ? "" : " — " + details()));
        }
        public void Done()
        {
            Total += _list.Count;
            if (_list.Count > 0) Console.Error.WriteLine("  " + area + ", не прошло:\n    " + string.Join("\n    ", _list));
        }
    }

    /// <summary>Фильтр списка сервисов по части названия (карточка 0.26-1, пункт 1 списка проверок).</summary>
    [Conditional("DEBUG")]
    private static void ServiceFilterSelfCheck()
    {
        var f = new Fails("фильтр сервисов");
        static string Ids(IEnumerable<IntraserviceRef> l) => string.Join(",", l.Select(s => s.Id));
        static string Ids2(IEnumerable<int> l) => string.Join(",", l);
        var tree = new IntraserviceRef[]
        {
            new(840, "ТСД", "840|"), new(844, "Приложение на ТСД", "840|844|"), new(850, "Mobile Mark", "840|844|850|"),
            new(84, "Другой", "84|"), new(9, "Почта", "9|", IsArchive: true),
        };
        void Case(string name, IReadOnlyList<IntraserviceRef> list, string? text, bool partial, string shown, string matched)
        {
            var (s, m) = FilterServices(list, text, partial);
            f.Ok(Ids(s) == shown && Ids2(m) == matched, name, () => $"текст «{text}», неполный {partial}: показано [{Ids(s)}] нужно [{shown}], найдено [{Ids2(m)}] нужно [{matched}]");
        }
        // пусто — список как есть, найденных нет
        Case("пустой текст: список как есть (полный)", tree, "", false, "840,844,850,84,9", "");
        Case("пробелы: список как есть (неполный)", tree, "  \t ", true, "840,844,850,84,9", "");
        Case("нет текста: список как есть", tree, null, false, "840,844,850,84,9", "");
        // слово — часть названия; найденные + их родители из списка (полный список), в порядке списка, без повторов
        Case("полный: «mark» — он и его родители", tree, "mark", false, "840,844,850", "850");
        Case("неполный: «mark» — только он", tree, "mark", true, "850", "850");
        Case("полный: слово в названии родителя — подходят и вложенные", tree, "приложение", false, "840,844,850", "844,850");
        Case("неполный: то же без родителей", tree, "приложение", true, "844,850", "844,850");
        Case("полный: «тсд» — три сервиса, общий родитель один раз", tree, "тсд", false, "840,844,850", "840,844,850");
        Case("все слова обязательны, порядок слов не важен", tree, "ТСД  приложение", false, "840,844,850", "844,850");
        Case("слово из другой ветки не находит", tree, "mark почта", false, "", "");
        Case("регистр: «ПОЧТА» — архивный сервис без родителей", tree, "ПОЧТА", false, "9", "9");
        Case("ничего не нашлось — пусто", tree, "zzz", false, "", "");
        Case("середина слова — тоже часть названия", tree, "иложен", true, "844,850", "844,850");
        // «ё» = «е»
        var yo = new IntraserviceRef[] { new(1, "Ёлка", "1|"), new(2, "Подъём", "2|"), new(3, "Ель", "3|") };
        Case("«елка» находит «Ёлка»", yo, "елка", false, "1", "1");
        Case("«ЁЛКА» находит «Ёлка»", yo, "ЁЛКА", false, "1", "1");
        Case("«подъем» находит «Подъём»", yo, "подъем", false, "2", "2");
        Case("«ель» не находит «Ёлка»", yo, "ель", false, "3", "3");
        // родителя нет в списке: в цепочке его имени нет, в показанных его нет; свой номер в пути — не родитель
        var orphan = new IntraserviceRef[] { new(850, "Mobile Mark", "840|844|850|"), new(844, "Приложение на ТСД", "840|844|"), new(5, "Пять", "5|") };
        Case("родителя 840 в списке нет: его не показываем (есть только 844 в цепочке 850)", orphan, "тсд", false, "850,844", "850,844");
        Case("порядок списка, а не дерева: ребёнок раньше родителя", orphan, "mark", false, "850,844", "850");
        Case("слово родителя находит ребёнка, родитель в списке", orphan, "приложение", false, "850,844", "850,844");
        Case("свой номер в пути — не родитель: не повторяется", orphan, "пять", false, "5", "5");
        var spaced = new IntraserviceRef[] { new(5, "Пять", " 5 |"), new(50, "Пятьдесят", " 5 | 50 |") };
        Case("номера пути с пробелами читаются: родитель найден", spaced, "пятьдесят", false, "5,50", "50");
        // F4 (0.26-F): номер в списке повторён — свой номер в пути не родитель, иначе чужое название попадает в цепочку «Альфа Бета»
        var twin = new IntraserviceRef[] { new(5, "Альфа", "5|"), new(5, "Бета", "5|") };
        Case("повтор номера, полный: «альфа» — только первый, второй под тем же номером не подходит", twin, "альфа", false, "5", "5");
        Case("повтор номера, неполный: то же", twin, "альфа", true, "5", "5");
        var twins = new IntraserviceRef[] { new(5, "Альфа", "5|"), new(5, "Гамма", "5|"), new(6, "Бета", "5|6|") };
        Case("повтор номера: родитель — первый из повторённых («Альфа»), не «Гамма»", twins, "альфа бета", false, "5,6", "6");
        f.Done();
    }

    /// <summary>Сравнение набранного имени с именем в заявке (пункт 2): слова, «ё», инициалы.</summary>
    [Conditional("DEBUG")]
    private static void NameMatchSelfCheck()
    {
        var f = new Fails("сравнение имени");
        void Yes(string typed, string name) => f.Ok(NameMatches(typed, name), $"«{typed}» ~ «{name}» должно подойти");
        void No(string typed, string name) => f.Ok(!NameMatches(typed, name), $"«{typed}» ~ «{name}» не должно подойти");
        Yes("Максимов Максим Сергеевич", "Максимов М. С.");
        Yes("макс", "Максимов М. С.");
        Yes("Максимов М", "Максимов Максим Сергеевич");
        Yes("Иванов И", "Иванов И.И.");
        Yes("ИВАНОВ иван", "иванов и.");
        Yes("Семён", "Семен С.");
        Yes("Ёж", "еж");
        Yes("Макс", "Максим");
        Yes("и", "Иванов");
        Yes("Иванов", "Иванов И. И.");   // запрос короче имени: остальные слова имени не нужны
        No("аксимов", "Максимов М. С.");   // середина слова — нет
        No("", "Иванов");
        No("  . ", "Иванов");
        No("Иванов И. И. И.", "Иванов И.");   // слов больше, чем в имени
        No("Максимов Максим", "Максимов");
        No("Иванов П", "Иванов И.");   // у имени одна буква — но другая
        No("Иванов", "И. Петров");   // инициал на месте фамилии — не фамилия (итоговая проверка раунда)
        Yes("И", "И. Петров");   // буква запроса — начало слова имени, и на первом месте
        No("Иванов Иван", "Иванов Игорь");   // слово имени длиннее одной буквы и с «иван» не начинается
        No("Максимовы", "Максимов");   // слово запроса длиннее слова имени
        No("Петров", "Иванов Петров");   // слова — по местам, не как попало
        // F2 (0.26-F): полное слово запроса — не начало чужой фамилии; «начинается с» — только у последнего слова запроса
        No("Иванов Иван Иванович", "Иванова И. И.");
        Yes("Иванов", "Иванова И. И.");   // последнее (оно же единственное) слово — начало
        No("Иванов И", "Иванова И. И.");   // «Иванов» — не последнее слово: не «Иванова»
        No("Макс Максим", "Максимов М. С.");
        Yes("Максимов М С", "Максимов Максим Сергеевич");   // запрос из одной буквы — начало слова имени
        Yes("Максимов М Сергеевич", "Максимов Максим Сергеевич");   // не последнее слово — равно: «Сергеевич»
        No("Иван Иванов", "Иванов Иванов");   // «Иван» первым словом — не «Иванов»
        Yes("Иванов Иван", "Иванов Иван Иванович");
        // одна буква — это одна единица UTF-16 с обеих сторон: «𝐀» (U+1D400) — две единицы, не инициал и не одна буква запроса
        No("𝐀б", "𝐀");
        Yes("𝐀", "𝐀 Б.");
        f.Done();
    }

    private static IReadOnlyList<IntraserviceFound> Rows(string json) => HttpIntraserviceClient.ParseSearch(json)!.Value.Found;

    /// <summary>Пары «номер — имя» из строк страницы заявок (пункт 3).</summary>
    [Conditional("DEBUG")]
    private static void PeopleOfSelfCheck()
    {
        var f = new Fails("люди из заявок");
        void Case(string name, string json, string expected)
        {
            var got = string.Join(" ‖ ", PeopleOf(Rows(json)).Select(p => $"{p.Id}:{p.Name}"));
            f.Ok(got == expected, name, () => $"получено «{got}», нужно «{expected}»");
        }
        Case("инициатор, исполнители, наблюдатели — в этом порядке, списки — по месту",
            """{"Tasks":[{"Id":1,"Name":"A","Creator":"Петрова А.","CreatorId":11,"Executors":"Максимов М. С., Иванов И.","ExecutorIds":"38472, 5","Observers":"Сидоров С.","ObserverIds":[21]}]}""",
            "11:Петрова А. ‖ 38472:Максимов М. С. ‖ 5:Иванов И. ‖ 21:Сидоров С.");
        Case("списки разной длины — эта роль строки не в счёт; без номера или без имени — нет пары",
            """{"Tasks":[{"Id":1,"Name":"A","Executors":"Один О., Два Д.","ExecutorIds":"1","Creator":"Без Номера","Observers":"Наблюдатель Н.","ObserverIds":"7"},{"Id":2,"Name":"B","CreatorId":9,"Executors":"Нет Номеров","ExecutorIds":"","ObserverIds":"8"}]}""",
            "7:Наблюдатель Н.");
        Case("повторы — по первому появлению; тот же номер с другим именем и то же имя с другим номером — разные пары",
            """{"Tasks":[{"Id":1,"Name":"A","Creator":"Иванов И.","CreatorId":5,"Executors":"Иванов И.","ExecutorIds":"5"},{"Id":2,"Name":"B","Creator":"Иванов Иван","CreatorId":5,"Executors":"Иванов И.","ExecutorIds":"6"}]}""",
            "5:Иванов И. ‖ 5:Иванов Иван ‖ 6:Иванов И.");
        Case("пустая страница — никого", """{"Tasks":[]}""", "");
        Case("строка без людей — никого", """{"Tasks":[{"Id":1,"Name":"A"}]}""", "");
        f.Done();
    }

    /// <summary>Человек по заявкам, когда справочник сотрудников отказал (пункты 4-11): запрос, пояснения, тексты ошибок.</summary>
    [Conditional("DEBUG")]
    private static void PeopleFallbackSelfCheck()
    {
        var f = new Fails("человек без справочника");
        var asked = new List<string>();
        var special = new Dictionary<string, (int Code, string Json)>();   // что справочник отвечает на это имя; прочее — как FakeUsers
        Func<string, (int Code, string Json)> tickets = _ => (200, """{"Tasks":[]}""");
        const string Denied = """{"Message":"Authorization has been denied for this request."}""";
        string Row(int id, string? creator = null, int? creatorId = null, string? executors = null, string? executorIds = null,
            string? observers = null, string? observerIds = null) =>
            $"{{\"Id\":{id},\"Name\":\"З{id}\"" + (creator is null ? "" : $",\"Creator\":\"{creator}\"") + (creatorId is null ? "" : $",\"CreatorId\":{creatorId}")
            + (executors is null ? "" : $",\"Executors\":\"{executors}\"") + (executorIds is null ? "" : $",\"ExecutorIds\":\"{executorIds}\"")
            + (observers is null ? "" : $",\"Observers\":\"{observers}\"") + (observerIds is null ? "" : $",\"ObserverIds\":\"{observerIds}\"") + "}";
        static string Paged(string paginator, params string[] rows) => "{\"Tasks\":[" + string.Join(",", rows) + "],\"Paginator\":{" + paginator + "}}";
        static string Page(params string[] rows) => Paged("\"Page\":1,\"HasNextPage\":false", rows);
        static string PageMore(params string[] rows) => Paged("\"Page\":1,\"HasNextPage\":true", rows);
        const string PeopleFields = "&fields=Id,Creator,CreatorId,Executors,ExecutorIds,Observers,ObserverIds";
        const string Tail = "&archive=true&inactive=true&include=status&count=false&sort=Changed%20desc&pagesize=1000&page=1";

        var (listener, port) = FakeIntraservice.Start(target =>
        {
            lock (asked) asked.Add(target);
            if (target.StartsWith("/api/user?getcurrentuserinfo=true")) return (200, """{"Id":7,"Name":"Я Сам"}""");
            if (target.StartsWith("/api/user?"))
                return special.TryGetValue(Uri.UnescapeDataString(target.Split("search=")[1].Split('&')[0]), out var a) ? a : FakeUsers(target);
            if (target.StartsWith("/api/task?")) return tickets(target);
            return (404, "{}");
        });
        try
        {
            var client = new HttpIntraserviceClient($"http://127.0.0.1:{port}", "u", "p");
            var svc = new IntraserviceRef[] { new(840, "ТСД", "840|"), new(844, "Приложение на ТСД", "840|844|"), new(850, "Mobile Mark", "840|844|850|") };
            var statuses = new IntraserviceStatus[] { new(31, "Открыта", false, false) };
            var closedNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            (ResolvedSearch? Resolved, string Error) Resolve(SearchFilter filter)
            {
                lock (asked) asked.Clear();
                return ResolveAsync(client, filter, statuses, svc, closedNames, CancellationToken.None).GetAwaiter().GetResult();
            }
            List<string> TaskRequests() { lock (asked) return asked.Where(t => t.StartsWith("/api/task?")).ToList(); }
            string Joined(IEnumerable<int>? ids) => ids is null ? "null" : string.Join(",", ids);
            string Shown(ResolvedSearch? r) => r is null ? "нет запроса" : string.Join(" | ", r.Notes);
            const string Closed = "(по заявкам — справочник сотрудников закрыт)";

            // 5-6. справочник отказал (401 — живой текст, 403, 500): запрос по остальным условиям, без людей; имя — самое полное
            var page = Page(
                Row(1, "Петрова А.", 11, "Максимов М. С., Иванов И.", "38472, 5", "Сидоров С.", "21"),
                Row(2, "Максимов М.", 38472, "Максимов Максим Сергеевич", "38472"));
            tickets = _ => (200, page);
            special["максимов"] = (401, Denied);
            var all = Resolve(new(Words: "принтер", Mine: true, Executor: "максимов", Creator: "иванов", Status: SearchStatus.One, StatusId: 31,
                ServiceId: 844, TypeId: 1009, CreatedFrom: "01.01.2026"));
            f.Ok(all.Error == "" && all.Resolved is not null, "401: поиск собрался", () => all.Error);
            f.Ok(all.Resolved is { } r1 && Joined(r1.Query.ExecutorIds) == "7,38472" && Joined(r1.Query.CreatorIds) == "5,6",
                "401: исполнители — я и найденный по заявкам; заявитель — из справочника, как раньше",
                () => $"{Joined(all.Resolved?.Query.ExecutorIds)} / {Joined(all.Resolved?.Query.CreatorIds)}");
            f.Ok(Shown(all.Resolved) == $"Исполнитель: Максимов Максим Сергеевич {Closed} | Заявитель «иванов»: подошли 2 — Иванов А., Иванов Б.",
                "401: пояснение — самое полное имя и «справочник закрыт»; у заявителя из справочника — как раньше", () => Shown(all.Resolved));
            f.Ok(TaskRequests() is [var one] && one == "/api/task?StatusIds=31&ServiceIds=844,850&TypeIds=1009&search=" + Uri.EscapeDataString("принтер")
                    + "&CreatedMoreThan=2026-01-01%2000%3A00" + Tail + PeopleFields,
                "401: один запрос заявок по остальным условиям (без людей), одна страница в 1000, без счёта, с полями людей",
                () => string.Join("\n", TaskRequests()));

            foreach (var code in new[] { 403 })
            {
                special["максимов"] = (code, """{"Message":"x"}""");
                var r = Resolve(new(Executor: "максимов"));
                f.Ok(r.Error == "" && Shown(r.Resolved) == $"Исполнитель: Максимов Максим Сергеевич {Closed}" && TaskRequests().Count == 1,
                    $"{code}: тоже ищет по заявкам", () => r.Error + " | " + Shown(r.Resolved) + " | запросов заявок " + TaskRequests().Count);
            }
            special["максимов"] = (401, Denied);

            // T1 (0.26-F): периоды «Изменена», «Закрыта» и «архивные» доходят до запроса заявок: даты — со временем, «по» — до конца дня,
            // без архива нет archive=true&inactive=true
            var periods = Resolve(new(Executor: "максимов", ChangedFrom: "03.02.2026", ChangedTo: "05.02.2026", ClosedFrom: "10.03.2026", IncludeArchived: false));
            f.Ok(periods.Error == "" && TaskRequests() is [var byPeriods] && byPeriods == "/api/task?ChangedMoreThan=2026-02-03%2000%3A00&ChangedLessThan=2026-02-06%2000%3A00"
                    + "&ClosedMoreThan=2026-03-10%2000%3A00&include=status&count=false&sort=Changed%20desc&pagesize=1000&page=1" + PeopleFields,
                "периоды Изменена и Закрыта, без архива: точный адрес заявок", () => string.Join("\n", TaskRequests()) + " / " + periods.Error);

            // сохранённый фильтр: поля ему задаёт ToUrl (RowFields), свои не добавляются; запрос — по фильтру
            var withFilter = Resolve(new(Executor: "максимов", SavedFilterId: 45));
            f.Ok(withFilter.Error == "" && TaskRequests() is [var saved] && saved.StartsWith("/api/task?filterid=45&fields=Id,Name,")
                    && saved.Split("fields=").Length == 2 && saved.EndsWith(Tail) && saved.Contains("ObserverIds"),
                "сохранённый фильтр: filterid и его поля, без второго fields", () => string.Join("\n", TaskRequests()) + " / " + withFilter.Error);

            // 400 на count=false: ещё раз со счётом, как сервисы из заявок
            var n400 = 0;
            tickets = t => t.Contains("count=false") ? (400, """{"errors":{"count":["The value 'false' is not valid."]},"status":400}""") : (200, page);
            var counted = Resolve(new(Executor: "максимов"));
            n400 = TaskRequests().Count;
            f.Ok(counted.Error == "" && n400 == 2 && TaskRequests()[0] == "/api/task?" + Tail[1..] + PeopleFields
                    && TaskRequests()[1] == "/api/task?" + Tail[1..].Replace("count=false&", "") + PeopleFields,
                "400 на count=false: второй запрос — тот же, но со счётом", () => string.Join("\n", TaskRequests()) + " / " + counted.Error);
            tickets = _ => (200, page);

            // справочник ответил — как раньше: заявок не читаем
            special.Remove("максимов");
            var viaDirectory = Resolve(new(Executor: "максимов"));
            f.Ok(viaDirectory.Error == "" && Shown(viaDirectory.Resolved) == "Исполнитель: Максимов М. С." && TaskRequests().Count == 0,
                "справочник ответил: пояснение как раньше, заявки не читаются", () => Shown(viaDirectory.Resolved) + " / " + viaDirectory.Error);
            special["максимов"] = (401, Denied);

            // 6. несколько: порядок номеров по первому появлению, имя номера — самое длинное, при равных — первое; граница 10
            special["иванов"] = (403, Denied);
            tickets = _ => (200, Page(
                Row(1, "Иванов И.", 5, "Иванов Б.", "6", "Иванов Ф., Иванов Г.", "7, 7"),
                Row(2, "Иванов Иван Иванович", 5, "Петров П.", "9"),
                Row(3, "Иванов Ф.", 7)));
            var many = Resolve(new(Creator: "иванов"));
            f.Ok(many.Error == "" && Shown(many.Resolved) == "Заявитель «иванов»: по заявкам подошли 3 — Иванов Иван Иванович, Иванов Б., Иванов Ф. (справочник сотрудников закрыт)"
                    && Joined(many.Resolved?.Query.CreatorIds) == "5,6,7",
                "2..10: «подошли n — имена» в порядке первого появления; у номера — самое длинное имя, при равных — первое",
                () => many.Error + " | " + Shown(many.Resolved) + " | " + Joined(many.Resolved?.Query.CreatorIds));
            special.Remove("иванов");
            special["петров"] = (401, Denied);
            string Petrovs(int n) => Page(Row(1, null, null, string.Join(", ", "АБВГДЕЖЗИКЛ".Take(n).Select(c => $"Петров {c}.")),
                string.Join(", ", Enumerable.Range(100, n))));
            tickets = _ => (200, Petrovs(10));
            var ten = Resolve(new(Executor: "петров"));
            f.Ok(ten.Error == "" && Shown(ten.Resolved) == "Исполнитель «петров»: по заявкам подошли 10 — "
                    + string.Join(", ", "АБВГДЕЖЗИК".Select(c => $"Петров {c}.")) + " (справочник сотрудников закрыт)" && ten.Resolved!.Query.ExecutorIds!.Count == 10,
                "ровно 10 подошли — ещё поиск", () => ten.Error + " | " + Shown(ten.Resolved));
            tickets = _ => (200, Petrovs(11));
            var eleven = Resolve(new(Executor: "петров"));
            f.Ok(eleven.Resolved is null && eleven.Error == "Исполнитель «петров»: подходит больше 10 сотрудников — уточните",
                "11 подошли — «подходит больше 10 — уточните»", () => eleven.Error);

            // 8. никого: справочник закрыт, сколько заявок просмотрено, что делать — одной строкой
            // страница, где «есть следующая»: просмотрена только часть заявок — советуем сузить условия (F3, 0.26-F)
            var pageMore = page.Replace("\"HasNextPage\":false", "\"HasNextPage\":true");
            special["никто"] = (403, Denied);
            tickets = _ => (200, pageMore);
            var none = Resolve(new(Observer: "никто"));
            f.Ok(none.Resolved is null && none.Error == "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт (HTTP 403), а в последних заявках "
                    + "по остальным условиям (просмотрено: 2) такого нет — сузьте условия (сервис, период) или задайте его сохранённым фильтром Интрасервиса",
                "никого: справочник закрыт (код), просмотрено заявок, что делать", () => none.Error);
            tickets = _ => (200, PageMore());
            f.Ok(Resolve(new(Observer: "никто")).Error.Contains("(просмотрено: 0)"), "никого на пустой странице с продолжением: просмотрено 0");
            f.Ok(!none.Error.Contains('\n'), "текст «никого» — одна строка");

            // F3. все заявки прочитаны — совет «сузьте условия» ни к чему: текст другой, «их N», проверьте фамилию. More — HasNextPage,
            // а без него: общее число больше строк либо строк не меньше 1000
            const string AllRead = "(HTTP 403), а во всех заявках по остальным условиям (их {0}) такого нет — проверьте фамилию или задайте его сохранённым фильтром Интрасервиса";
            string Whole(int rows) => "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт " + string.Format(AllRead, rows);
            string Partial(int rows) => "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт (HTTP 403), а в последних заявках по остальным условиям "
                + $"(просмотрено: {rows}) такого нет — сузьте условия (сервис, период) или задайте его сохранённым фильтром Интрасервиса";
            void Told(string name, string expected)
            {
                var r = Resolve(new(Observer: "никто"));
                f.Ok(r.Resolved is null && r.Error == expected && !r.Error.Contains('\n'), name, () => r.Error + "\n   нужно: " + expected);
            }
            var two = new[] { Row(1, "Петрова А.", 11), Row(2, "Максимов М.", 38472) };
            tickets = _ => (200, Page(two));
            Told("все заявки прочитаны (HasNextPage false): «во всех заявках (их 2)… проверьте фамилию», одна строка", Whole(2));
            tickets = _ => (200, PageMore(two));
            Told("страница с HasNextPage true: «в последних заявках (просмотрено: 2)… сузьте условия»", Partial(2));
            tickets = _ => (200, Page());
            Told("пустая страница, HasNextPage false: «во всех заявках (их 0)»", Whole(0));
            // без HasNextPage (count=false не понят — ответ со счётом): общее число против прочитанных строк
            tickets = t => t.Contains("count=false") ? (400, """{"errors":{"count":["bad"]},"status":400}""") : (200, Paged("\"Count\":1500,\"Page\":1", two));
            Told("повтор со счётом: всего 1500 больше прочитанных 2 — «сузьте условия»", Partial(2));
            tickets = t => t.Contains("count=false") ? (400, """{"errors":{"count":["bad"]},"status":400}""") : (200, Paged("\"Count\":2,\"Page\":1", two));
            Told("повтор со счётом: всего 2 = прочитанные 2 (меньше 1000) — «во всех заявках»", Whole(2));
            var thousand = Enumerable.Range(1, 1000).Select(i => Row(i)).ToArray();
            tickets = _ => (200, Paged("\"Count\":1000,\"Page\":1", thousand));
            Told("без HasNextPage, ровно 1000 строк и всего 1000 (потолок счёта): «сузьте условия»", Partial(1000));
            tickets = _ => (200, Paged("\"Count\":999,\"Page\":1", thousand.Take(999).ToArray()));
            Told("без HasNextPage, 999 строк и всего 999: «во всех заявках»", Whole(999));
            tickets = _ => (200, Paged("\"Page\":1,\"HasNextPage\":false", thousand));
            Told("HasNextPage false важнее: 1000 строк, продолжения нет — «во всех заявках (их 1000)»", Whole(1000));
            tickets = _ => (200, pageMore);

            // 9. заявки не прочитались: оба ответа — первая строка про справочник, затем текст ошибки заявок
            // T3 (0.26-F): 200, а тело не разбирается — «заявки не прочитались» и текст непонятного ответа, не «просмотрено: 0»;
            // код в первой строке — тот, что отдал справочник (403, не зашитый 401)
            tickets = _ => (200, """{"Foo":1}""");
            var unparsedError = client.GetTaskPeopleAsync(new TaskQuery()).GetAwaiter().GetResult().Error;
            special["максимов"] = (403, Denied);
            var unparsed = Resolve(new(Executor: "максимов"));
            f.Ok(unparsedError.StartsWith("непонятный ответ сервера") && unparsed.Resolved is null && !unparsed.Error.Contains("просмотрено")
                    && unparsed.Error == "Исполнитель «максимов»: не удалось найти сотрудника — справочник сотрудников не отдали (HTTP 403), а заявки не прочитались:\n" + unparsedError,
                "заявки 200, но не разобраны: «заявки не прочитались» + текст непонятного ответа, код — справочника (403)", () => unparsed.Error + " / клиент: " + unparsedError);
            // и тело — вовсе не JSON (страница входа, обрыв): тоже «непонятный ответ», а не пустая страница (мутант 0.26-F)
            tickets = _ => (200, "<html>вход</html>");
            var notJson = client.GetTaskPeopleAsync(new TaskQuery()).GetAwaiter().GetResult();
            f.Ok(notJson.Error.StartsWith("непонятный ответ сервера") && notJson.Rows.Count == 0,
                "заявки 200, тело не JSON: непонятный ответ, не пустая страница", () => notJson.Error);
            special["максимов"] = (401, Denied);
            tickets = _ => (404, "{}");
            var ticketsError = client.GetTaskPeopleAsync(new TaskQuery()).GetAwaiter().GetResult().Error;
            var failed = Resolve(new(Executor: "максимов"));
            f.Ok(ticketsError.Contains("(HTTP 404)") && failed.Resolved is null
                    && failed.Error == "Исполнитель «максимов»: не удалось найти сотрудника — справочник сотрудников не отдали (HTTP 401), а заявки не прочитались:\n" + ticketsError,
                "заявки не прочитались: справочник не отдали (код) + ошибка заявок", () => failed.Error + " / клиент: " + ticketsError);

            // 10. другие сбои справочника — как раньше, без заявок; 500 — тоже: это сбой, а не отказ (итоговая проверка раунда:
            // случайная 500 давала поиск по заявкам и вывод «справочник закрыт»)
            tickets = _ => (200, page);
            foreach (var (name, answer) in new[] { ("404", (404, "{}")), ("500", (500, """{"Message":"x"}""")), ("непонятный ответ", (200, """{"Foo":1}""")) })
            {
                special["максимов"] = answer;
                var r = Resolve(new(Executor: "максимов"));
                f.Ok(r.Resolved is null && r.Error.StartsWith("Исполнитель «максимов»: не удалось найти сотрудника\n") && !r.Error.Contains("справочник сотрудников")
                        && TaskRequests().Count == 0, $"сбой справочника ({name}): как раньше, заявки не читаются", () => r.Error + " | запросов заявок " + TaskRequests().Count);
            }
            special["максимов"] = (401, Denied);

            // 11. исполнитель, заявитель и наблюдатель — каждый со своей подписью и своим списком номеров
            special["иванов"] = (401, Denied);
            special["сидоров"] = (403, Denied);
            tickets = _ => (200, Page(Row(1, "Иванов И. И.", 5, "Максимов М. С.", "38472", "Сидоров С.", "21")));
            var three = Resolve(new(Executor: "максимов", Creator: "иванов", Observer: "сидоров"));
            f.Ok(three.Error == "" && Joined(three.Resolved?.Query.ExecutorIds) == "38472" && Joined(three.Resolved?.Query.CreatorIds) == "5"
                    && Joined(three.Resolved?.Query.ObserverIds) == "21"
                    && Shown(three.Resolved) == $"Исполнитель: Максимов М. С. {Closed} | Заявитель: Иванов И. И. {Closed} | Наблюдатель: Сидоров С. {Closed}"
                    && TaskRequests().Count == 3,
                "три роли: свои подписи, свои номера, по запросу заявок на каждого", () => three.Error + " | " + Shown(three.Resolved) + " | " + TaskRequests().Count);
            // T2 (0.26-F): найденные раньше номера не просачиваются в следующий поиск — три запроса заявок один и тот же, без людей
            f.Ok(TaskRequests() is { Count: 3 } same && same.Distinct().Count() == 1 && !same[0].Contains("ExecutorIds=") && !same[0].Contains("CreatorIds=")
                    && !same[0].Contains("ObserverIds="),
                "три роли: все три запроса заявок одинаковы, номера найденных в них нет", () => string.Join("\n", TaskRequests()));
            // человек, который в заявках только наблюдатель, находится и как исполнитель: роли не различаем
            tickets = _ => (200, Page(Row(1, null, null, null, null, "Максимов М. С.", "38472")));
            var anyRole = Resolve(new(Executor: "максимов"));
            f.Ok(anyRole.Error == "" && Joined(anyRole.Resolved?.Query.ExecutorIds) == "38472", "человек найден в любой роли заявки", () => anyRole.Error);
        }
        finally { listener.Stop(); }
        f.Done();
    }

    /// <summary>Сотрудники поддельного сервера: по «максимов» один, по «иванов» два, по «много» одиннадцать, по другому — никого.</summary>
    private static (int Code, string Json) FakeUsers(string target)
    {
        static string Page(IEnumerable<(int Id, string Name)> users) =>
            "{\"Users\":[" + string.Join(",", users.Select(u => $"{{\"Id\":{u.Id},\"Name\":\"{u.Name}\"}}")) + "],\"Paginator\":{\"Count\":"
            + users.Count() + ",\"Page\":1,\"PageCount\":1}}";
        var search = Uri.UnescapeDataString(target.Split("search=")[1].Split('&')[0]);
        return (200, search switch
        {
            "максимов" => Page(new[] { (38472, "Максимов М. С.") }),
            "иванов" => Page(new[] { (5, "Иванов А."), (6, "Иванов Б.") }),
            "много" => Page(Enumerable.Range(100, 11).Select(i => (i, $"Сотрудник {i}"))),
            _ => Page(Array.Empty<(int, string)>()),
        });
    }
}
