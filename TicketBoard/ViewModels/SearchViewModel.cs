using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using TicketBoard.Models;
using TicketBoard.Services;

namespace TicketBoard.ViewModels;

/// <summary>Пункт списка выбора в окне поиска: номер (0 — «любой» или «нет») и подпись.</summary>
public sealed record Choice(int Id, string Label);

/// <summary>Пункт списка «Статус»: «любой», «закрытые», «открытые» или один из статусов сервера (Kind One и его номер).</summary>
public sealed record StatusChoice(SearchStatus Kind, int Id, string Label);

/// <summary>Строка результатов поиска. Всё, кроме «уже на доске», задаётся один раз при создании:
/// найденное на сервере мы не редактируем.</summary>
public sealed partial class FoundTicketViewModel : ObservableObject
{
    public FoundTicketViewModel(IntraserviceFound found, string url)
    {
        Found = found;
        Id = found.Id;
        Title = found.Name;
        Status = found.Status;
        // подписи собираются здесь, а не через StringFormat в XAML: в разметке фигурные скобки внутри значения — лишний риск
        Service = string.Join(" · ", new[] { found.Extra?.Service, found.Extra?.Type }.Where(s => !string.IsNullOrWhiteSpace(s)));
        // даты приходят в часовом поясе пользователя Интрасервиса — показываем как есть, не переводя в местное время
        var parts = new List<string>();
        if (found.Creator?.Trim() is { Length: > 0 } creator) parts.Add($"автор: {creator}");
        if (found.Executors?.Trim() is { Length: > 0 } executors) parts.Add($"исполнители: {executors}");
        if (found.Created is { } created) parts.Add($"создана {created:dd.MM.yyyy}");
        if (found.Changed is { } changed) parts.Add($"изменена {changed:dd.MM.yyyy}");
        Details = string.Join(" · ", parts);
        Url = url;
    }

    /// <summary>Строка списка, как её прислал сервер, — из неё строятся просмотр и файлы.</summary>
    public IntraserviceFound Found { get; }
    public int Id { get; }
    public string Title { get; }
    public string Status { get; }
    /// <summary>«Сервис · тип» или «» — сервер ни того ни другого не прислал.</summary>
    public string Service { get; }
    /// <summary>«автор: … · исполнители: … · создана … · изменена …» — что из этого известно.</summary>
    public string Details { get; }
    /// <summary>Адрес заявки или «», если базовый адрес не настроен.</summary>
    public string Url { get; }
    public string DisplayNumber => $"#{Id}";

    /// <summary>Такая заявка уже есть на доске: строка гасится, кнопки «на доску» нет.</summary>
    [ObservableProperty] private bool _onBoard;
}

/// <summary>Окно «Поиск заявок»: условия (слова, статус, сервис, тип, исполнитель, заявитель, даты, сохранённый фильтр) →
/// список с сервера → просмотр заявки так, как её получит агент → в буфер обмена или файлами для базы знаний.
/// Условия запоминаются в settings.json. Список и просмотр нигде не сохраняются — только на время жизни окна. Окно прячется,
/// а не закрывается: идущая выгрузка продолжается. В Интрасервис ничего не пишет.</summary>
public sealed partial class SearchViewModel : ObservableObject
{
    /// <summary>Заявок на страницу списка и «ещё».</summary>
    private const int PageSize = 50;
    /// <summary>Больше этого в окно не набираем: дальше — уточнить условия или выгрузить файлами.</summary>
    private const int MaxShown = 1000;
    /// <summary>В буфер — не больше стольких заявок за раз: чат Claude всё равно не вместит больше.</summary>
    private const int MaxCopy = 30;
    /// <summary>С такого числа заявок выгрузка файлами сначала спрашивает: это уже тысячи запросов к общему серверу и минуты-часы.
    /// Меняется только самопроверкой.</summary>
    internal static int ConfirmFrom { get; set; } = 2000;

    /// <summary>Поля, от которых зависит, что нашлось: поменялись — «выгрузить найденные» ждёт нового поиска.</summary>
    private static readonly HashSet<string> QueryFields = new()
    {
        nameof(Words), nameof(Mine), nameof(Executor), nameof(Creator), nameof(ObserverMine), nameof(Observer),
        nameof(SelectedStatus), nameof(SelectedService),
        nameof(WithChildren), nameof(SelectedType), nameof(SelectedSaved), nameof(IncludeArchived),
        nameof(CreatedFrom), nameof(CreatedTo), nameof(ChangedFrom), nameof(ChangedTo), nameof(ClosedFrom), nameof(ClosedTo),
    };

    private readonly MainViewModel _board;
    private readonly AppSettings _settings;
    private HttpIntraserviceClient? _intraservice; // null — API не настроен
    private CancellationTokenSource? _lookup;      // идущий поиск
    private CancellationTokenSource? _previewRun;  // идущий просмотр
    private CancellationTokenSource? _work;        // идущая выгрузка или подготовка текста для буфера
    private ResolvedSearch? _last;                 // условия, по которым получен список на экране
    private int _page;                             // сколько страниц списка уже показано
    private bool _referencesTried;                 // хоть раз пытались: поиск сам за ними больше не ходит, чтобы не тянуть каждый раз
    private Task? _referencesRun;                  // идущая загрузка справочников — одна на всех, кто её ждёт
    // справочники; null — не прочитан (ещё или не вышло): окно при открытии перечитывает только такие
    private IReadOnlyList<IntraserviceStatus>? _statuses;
    private IReadOnlyList<IntraserviceRef>? _services, _types, _saved;
    private bool _servicesPartial;                 // список сервисов — не весь справочник (назначенные или из заявок)
    private bool AllReferences => _statuses is not null && _services is not null && _types is not null && _saved is not null;
    private SearchFilter _wanted = new();          // что выбрать в списках: запомненное и то, что человек выбрал сам
    private bool _filling;                         // списки и выбор в них заполняет код, а не человек
    private bool _applying;                        // условия в форму кладёт код (запомненные, «Сбросить»), а не человек
    private bool _skipRemember;                    // ближайший поиск — «быстрый» с доски: запомненные условия не трогает
    private string _account;                       // учётная запись, которой принадлежат справочники и список на экране
    private IReadOnlyList<FoundTicketViewModel> _selected = Array.Empty<FoundTicketViewModel>();
    private readonly Dictionary<int, (DateTimeOffset Changed, string Text, DateTimeOffset At)> _texts = new();   // просмотр: не ходить за тем же дважды
    private bool _quickMode;                       // в форме условия «быстрого» поиска с доски, в настройки не записанные
    private int _outside, _loaded;                 // строк вне условий (период, наблюдатель) и всего загружено — для предупреждения
    /// <summary>Сколько держим прочитанный текст заявки: окно живёт часами, а заявке за это время успевают дописать.</summary>
    internal static TimeSpan TextTtl { get; set; } = TimeSpan.FromMinutes(3);
    /// <summary>Сколько ждать перед чтением заявки для просмотра: пока выбор не сменили (400 мс — как у быстрого добавления).</summary>
    internal static TimeSpan PreviewDelay { get; set; } = TimeSpan.FromMilliseconds(250);

    /// <summary>Вопрос «да/нет» перед долгой выгрузкой: заголовок и текст → согласились ли. Окно ставит сюда AskWindow.Ask;
    /// без него (самопроверка) вопроса нет, выгрузка идёт сразу.</summary>
    public Func<string, string, bool>? Confirm { get; set; }

    public ObservableCollection<FoundTicketViewModel> Results { get; } = new();
    public ObservableCollection<StatusChoice> StatusChoices { get; } = new();
    public ObservableCollection<Choice> ServiceChoices { get; } = new();
    public ObservableCollection<Choice> TypeChoices { get; } = new();
    public ObservableCollection<Choice> SavedChoices { get; } = new();

    // ----- условия -----
    [ObservableProperty] private string _words = "";
    [ObservableProperty] private bool _mine;
    [ObservableProperty] private string _executor = "";
    [ObservableProperty] private string _creator = "";
    // часть названия сервиса: сужает список выбора, сама не условие — в QueryFields и настройки не входит
    [ObservableProperty] private string _serviceSearch = "";
    [ObservableProperty] private bool _observerMine;
    [ObservableProperty] private string _observer = "";
    [ObservableProperty] private StatusChoice? _selectedStatus;
    [ObservableProperty] private Choice? _selectedService;
    [ObservableProperty] private bool _withChildren = true;
    [ObservableProperty] private Choice? _selectedType;
    [ObservableProperty] private Choice? _selectedSaved;
    [ObservableProperty] private string _createdFrom = "";
    [ObservableProperty] private string _createdTo = "";
    [ObservableProperty] private string _changedFrom = "";
    [ObservableProperty] private string _changedTo = "";
    [ObservableProperty] private string _closedFrom = "";
    [ObservableProperty] private string _closedTo = "";
    [ObservableProperty] private bool _includeArchived = true;
    [ObservableProperty, NotifyPropertyChangedFor(nameof(ExportFoundLabel))] private string _limit = "500";

    // ----- ход и итоги -----
    /// <summary>Строка состояния поиска: «ищу…», «ничего не найдено», ошибка или сколько из скольких показано.</summary>
    [ObservableProperty] private string _message = "";
    /// <summary>Какие справочники не загрузились (поиск работает и без них) — над условиями.</summary>
    [ObservableProperty] private string _notes = "";
    /// <summary>Под списком сервисов: откуда он, если неполный (справочник этой учётной записи не отдают), или почему пуст.</summary>
    [ObservableProperty] private string _serviceNote = "";
    /// <summary>Кто нашёлся по имени («Исполнитель: Иванов И.», «Заявитель «иванов»: подошли 2 — …») — над списком: так
    /// видно, если под одно имя подошло несколько человек и поиск стал шире.</summary>
    [ObservableProperty] private string _matched = "";
    /// <summary>Сервер, похоже, не применил условие по дате — результаты включают лишнее.</summary>
    [ObservableProperty] private string _warning = "";
    [ObservableProperty] private bool _isBusy;
    [ObservableProperty, NotifyPropertyChangedFor(nameof(ExportFoundLabel)), NotifyCanExecuteChangedFor(nameof(ExportFoundCommand))]
    private int _total;
    [ObservableProperty] private bool _hasMore;
    [ObservableProperty, NotifyPropertyChangedFor(nameof(StaleHint)), NotifyCanExecuteChangedFor(nameof(ExportFoundCommand))]
    private bool _isStale;

    // ----- просмотр, буфер, выгрузка -----
    [ObservableProperty, NotifyPropertyChangedFor(nameof(PreviewHint))] private string _previewTitle = "";
    [ObservableProperty] private string _previewText = "";
    [ObservableProperty] private bool _isPreviewBusy;
    [ObservableProperty, NotifyPropertyChangedFor(nameof(CopyLabel), nameof(ExportSelectedLabel)),
     NotifyCanExecuteChangedFor(nameof(CopyCommand), nameof(ExportSelectedCommand))]
    private int _selectedCount;
    [ObservableProperty] private string _folder = "";
    /// <summary>Ход и итог копирования и выгрузки — выделяется и копируется.</summary>
    [ObservableProperty] private string _workMessage = "";
    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(CopyCommand), nameof(ExportFoundCommand), nameof(ExportSelectedCommand), nameof(StopCommand))]
    private bool _isWorking;

    /// <summary>Подсказка вместо пустого просмотра: пока ничего не выбрано.</summary>
    public string PreviewHint => PreviewTitle.Length == 0 ? "Выберите заявку в списке — здесь будет её текст, таким, каким он уйдёт агенту." : "";

    /// <summary>Условия поменяли, а список на экране — прежний: подсказка над ним («выгрузить найденные» до нового поиска выключено).</summary>
    public string StaleHint => IsStale && Results.Count > 0 ? "Условия изменены — нажмите «Найти»: список ниже ещё по прежним" : "";

    public string CopyLabel => SelectedCount > 1 ? $"Копировать ({SelectedCount})" : "Копировать";
    public string ExportSelectedLabel => SelectedCount > 0 ? $"Выгрузить выбранные ({SelectedCount})" : "Выгрузить выбранные";
    public string ExportFoundLabel => ExportFoundLabelOf(Total, Limit);

    /// <summary>Подпись кнопки «Выгрузить найденные» по числу найденного и полю «Не больше, заявок» — чистая функция: её
    /// ответы сверяет таблица Rust `export-found-label`.</summary>
    internal static string ExportFoundLabelOf(int total, string limit)
    {
        if (total <= 0) return "Выгрузить найденные";
        // 0 — все; не число — подпись как для «всех», а отказ с причиной скажет сама выгрузка. Найдено «1 000+», а взять
        // задано больше — сколько выйдет, неизвестно: «до N»
        var n = LimitOf(limit);
        if (n < 1) return $"Выгрузить найденные ({FoundNum(total)})";
        var capped = HttpIntraserviceClient.Capped(total);   // найдено «столько или больше»: ровно столько взять можно
        return n < total || capped && n == total ? $"Выгрузить найденные ({Num(n)} из {FoundNum(total)})"
            : capped ? $"Выгрузить найденные (до {Num(n)})" : $"Выгрузить найденные ({Num(total)})";
    }

    /// <summary>Число с разделителем тысяч — для подписей и итогов, где заявок бывает десятки тысяч.</summary>
    private static string Num(int n) => n.ToString("N0", CultureInfo.CurrentCulture);

    /// <summary>Общее число найденного: «1 000+», когда сервер досчитал до потолка и дальше не считал (Capped).</summary>
    private static string FoundNum(int total) => HttpIntraserviceClient.Capped(total) ? Num(total) + "+" : Num(total);

    private int ExportLimit => LimitOf(Limit);

    /// <summary>«Не больше, заявок» числом (0 — все); не число — -1.</summary>
    internal static int LimitOf(string limit) => int.TryParse(limit.Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out var n) ? n : -1;

    public SearchViewModel(MainViewModel board, AppSettings settings, HttpIntraserviceClient? intraservice)
    {
        _board = board;
        _settings = settings;
        _intraservice = intraservice;
        _account = settings.AccountKey;
        Folder = settings.KnowledgePath(App.DataDir);
        FillReferences();   // пока пустые: «любой» и «нет»; настоящие — при первом показе окна
        ApplyFilter(settings.LastSearch ?? new SearchFilter(Mine: true, Status: SearchStatus.Closed));
    }

    /// <summary>Поменялось то, от чего зависит найденное, — список на экране больше не отвечает условиям. Выбор в списках
    /// запоминается в _wanted: настоящие списки приходят позже, и заполнение их кодом (_filling) не должно ни терять
    /// запомненное, ни выдавать себя за правку условий.</summary>
    protected override void OnPropertyChanged(PropertyChangedEventArgs e)
    {
        base.OnPropertyChanged(e);
        if (_filling || e.PropertyName is not { } name) return;
        if (QueryFields.Contains(name)) IsStale = true;
        switch (name)
        {
            case nameof(SelectedStatus) when SelectedStatus is { } s: _wanted = _wanted with { Status = s.Kind, StatusId = s.Id }; break;
            case nameof(SelectedService) when SelectedService is { } s: _wanted = _wanted with { ServiceId = s.Id }; break;
            case nameof(SelectedType) when SelectedType is { } t: _wanted = _wanted with { TypeId = t.Id }; break;
            case nameof(SelectedSaved) when SelectedSaved is { } f: _wanted = _wanted with { SavedFilterId = f.Id }; break;
        }
    }

    /// <summary>Настройки сохранены: новый клиент API. Тот же сервер и логин (поменяли хоткей, пароль…) — справочники и
    /// список на экране годятся, идущая выгрузка доходит старым клиентом: она уже на полпути. Другой сервер или логин —
    /// всё прежнее чужое: поиск и просмотр останавливаются, список, справочники и тексты забываются.</summary>
    public void ApplySettings(HttpIntraserviceClient? intraservice)
    {
        _intraservice = intraservice;
        var account = _settings.AccountKey;
        if (account == _account) return;
        _account = account;
        _lookup?.Cancel();
        _previewRun?.Cancel();
        _work?.Cancel();   // выгрузка и копирование идут со старого сервера: чужие заявки в папку не пишем
        _referencesRun = null;
        _referencesTried = false;
        _statuses = null;
        _services = _types = _saved = null;
        _servicesPartial = false;
        // номера сервиса, типа, фильтра и статуса — того сервера: на другом это другие сущности. Слова, имена и даты остаются
        _wanted = _wanted with { Status = _wanted.Status == SearchStatus.One ? SearchStatus.Any : _wanted.Status, StatusId = 0,
            ServiceId = 0, TypeId = 0, SavedFilterId = 0 };
        if (_settings.LastSearch is { } last)   // и запомненные: из них условия вернутся при открытии окна после «быстрого» поиска
        {
            _settings.LastSearch = last with { Status = last.Status == SearchStatus.One ? SearchStatus.Any : last.Status, StatusId = 0,
                ServiceId = 0, TypeId = 0, SavedFilterId = 0 };
            TrySave();
        }
        FillReferences();   // пустые списки: в окне сразу «любой», а не пункты прежнего сервера
        _texts.Clear();
        IsBusy = false;
        IsPreviewBusy = false;
        ClearResults();
        Message = "";
        Notes = "";
        ServiceNote = "";
    }

    /// <summary>Окно открыли с кнопки или из трея: условия — как были, но если в форме остались условия «быстрого» поиска с
    /// доски (restoreQuick — окно было спрятано), возвращаются привычные, из настроек, а список этого поиска убирается.
    /// Справочники читаются при открытии, пока все не прочитаны (не вышло из-за сети — следующее открытие попробует снова).</summary>
    public async Task OpenAsync(bool restoreQuick = false)
    {
        if (restoreQuick && _quickMode)
        {
            _quickMode = false;
            ApplyFilter(_settings.LastSearch ?? new SearchFilter(Mine: true, Status: SearchStatus.Closed));
            ClearResults();
            Message = "";
        }
        await EnsureReferencesAsync();
    }

    private async Task EnsureReferencesAsync()
    {
        if (AllReferences || _intraservice is not { } client) return;
        await LoadReferencesAsync(client);
    }

    /// <summary>Окно открыли из поля поиска на доске: остальные условия — по умолчанию (иначе запомненное «мои закрытые»
    /// сузило бы поиск по слову, и нашлось бы не то), слова — из поля, поиск сразу. Такой поиск «привычные» условия в
    /// settings.json не перезаписывает, а при следующем открытии окна из трея их возвращает (_quickMode).</summary>
    public async Task StartWithAsync(string words)
    {
        ApplyFilter(new SearchFilter(Words: words.Trim()));
        _quickMode = true;
        _skipRemember = true;
        // недочитанные справочники — в фоне: такому поиску они не нужны, а сам поиск ждёт их только в первый раз; иначе
        // каждый Enter на доске ждал бы, пока снова не загрузится неподдающийся список (сервисы из заявок — до 30 с)
        _ = EnsureReferencesAsync();
        await SearchCommand.ExecuteAsync(null);
    }

    // ---------- справочники ----------

    /// <summary>Справочники читаются одним заходом, сколько бы мест их ни ждало (открытие окна и поиск).</summary>
    private Task LoadReferencesAsync(HttpIntraserviceClient client) =>
        _referencesRun is { IsCompleted: false } running ? running : _referencesRun = ReadReferencesAsync(client);

    /// <summary>Статусы, сервисы, типы и сохранённые фильтры, которых ещё нет, — запросами сразу. Не загрузился какой-то —
    /// окно работает без него, а что именно, видно под условиями; следующее открытие окна спросит только про него.
    /// Пока грузили, сменили сервер или логин — ответы чужие, не берём; поменяли лишь клиент (пароль, хоткей) — берём.</summary>
    private async Task ReadReferencesAsync(HttpIntraserviceClient client)
    {
        var account = _account;
        var statuses = _statuses is null ? client.GetStatusesAsync() : null;
        var services = _services is null ? client.GetServicesAsync() : null;
        var types = _types is null ? client.GetTaskTypesAsync() : null;
        var saved = _saved is null ? client.GetSavedFiltersAsync() : null;
        await Task.WhenAll(new Task?[] { statuses, services, types, saved }.OfType<Task>());
        if (account != _account) return;

        var failed = new List<string>();
        if (statuses is not null)
        {
            if (statuses.Result.Error.Length > 0) failed.Add($"статусы ({HttpIntraserviceClient.Headline(statuses.Result.Error)})");
            else _statuses = statuses.Result.Statuses;
        }
        if (services is not null)
        {
            // о сервисах — прямо под их списком: пустой список без объяснения выглядит как «выбрать нельзя»
            if (services.Result.Error.Length > 0)
                ServiceNote = $"Список сервисов не загрузился: {HttpIntraserviceClient.Headline(services.Result.Error)}. Сервис можно задать сохранённым фильтром.";
            else (_services, ServiceNote, _servicesPartial) = (services.Result.Items, services.Result.Note, services.Result.Note.Length > 0);
        }
        if (types is not null)
        {
            if (types.Result.Error.Length > 0) failed.Add($"типы ({HttpIntraserviceClient.Headline(types.Result.Error)})");
            else _types = types.Result.Items;
        }
        if (saved is not null)
        {
            if (saved.Result.Error.Length > 0) failed.Add($"сохранённые фильтры ({HttpIntraserviceClient.Headline(saved.Result.Error)})");
            else _saved = saved.Result.Items;
        }
        _referencesTried = true;   // до заполнения списков: по нему видно, что список сервисов не «ещё не читали», а «не вышло»
        FillReferences();
        Notes = failed.Count > 0 ? "Не загрузились: " + string.Join(", ", failed) + ". Поиск работает и без них." : "";
    }


    /// <summary>Списки выбора — из прочитанных справочников (непрочитанные пусты: остаётся «любой»), выбор — по _wanted.</summary>
    private void FillReferences()
    {
        var was = _filling;
        _filling = true;
        try { FillChoices(); }
        finally { _filling = was; }
    }

    /// <summary>Ввод в «часть названия»: список сервисов перестраивается (выбор остаётся — он в _wanted), а единственный найденный
    /// выбирается как щелчком — не под _filling: _wanted и «устарел» следуют за ним. Список из кода сам ничего не выбирает.</summary>
    partial void OnServiceSearchChanged(string value)
    {
        FillReferences();
        var matched = TicketSearch.FilterServices(_services ?? Array.Empty<IntraserviceRef>(), value, _servicesPartial).Matched;
        if (matched.Count == 1 && ServiceChoices.FirstOrDefault(c => c.Id == matched[0]) is { } only) SelectedService = only;
    }

    private void FillChoices()
    {
        StatusChoices.Clear();
        StatusChoices.Add(new(SearchStatus.Any, 0, "Любой"));
        StatusChoices.Add(new(SearchStatus.Closed, 0, "Закрытые"));
        StatusChoices.Add(new(SearchStatus.Open, 0, "Открытые"));
        foreach (var s in _statuses ?? Array.Empty<IntraserviceStatus>()) StatusChoices.Add(new(SearchStatus.One, s.Id, s.Name));

        ServiceChoices.Clear();
        ServiceChoices.Add(new(0, "— любой —"));
        // неполный список (назначенные, из заявок): родителя в нём может не быть — без отступов, иначе вложенный выглядит
        // вложенным в соседа; запомненный сервис, которого в нём нет или список не загрузился, — отдельной строкой, а не
        // «любой»: поиск молча стал бы шире (номер серверу понятен и без справочника)
        // выбранный сервис остаётся в списке, даже когда под часть названия не подошёл, — сразу после «любого»
        var all = _services ?? Array.Empty<IntraserviceRef>();
        var shown = TicketSearch.FilterServices(all, ServiceSearch, _servicesPartial).Shown;
        if (_wanted.ServiceId > 0 && shown.All(s => s.Id != _wanted.ServiceId) && all.FirstOrDefault(s => s.Id == _wanted.ServiceId) is { } kept)
            shown = shown.Prepend(kept).ToList();
        foreach (var s in shown)
            ServiceChoices.Add(new(s.Id, TicketSearch.ServiceLabel(_servicesPartial ? s with { Path = null } : s)));
        var lost = _services is null ? _referencesTried : _servicesPartial;
        if (lost && _wanted.ServiceId > 0 && ServiceChoices.All(c => c.Id != _wanted.ServiceId))
            ServiceChoices.Add(new(_wanted.ServiceId, $"Сервис №{_wanted.ServiceId} " + (_services is null ? "(список не загрузился)" : "(нет в этом списке)")));

        TypeChoices.Clear();
        TypeChoices.Add(new(0, "— любой —"));
        foreach (var t in _types ?? Array.Empty<IntraserviceRef>()) TypeChoices.Add(new(t.Id, (t.IsArchive ? "(архив) " : "") + t.Name));

        SavedChoices.Clear();
        SavedChoices.Add(new(0, "— нет —"));
        foreach (var f in _saved ?? Array.Empty<IntraserviceRef>()) SavedChoices.Add(new(f.Id, f.IsDefault ? f.Name + " (по умолчанию)" : f.Name));

        SelectWanted();
    }

    // ---------- условия ----------

    private SearchFilter CurrentFilter() => new(
        Words: Words.Trim(), Mine: Mine, Executor: Executor.Trim(), Creator: Creator.Trim(),
        ObserverMine: ObserverMine, Observer: Observer.Trim(),
        Status: SelectedStatus?.Kind ?? SearchStatus.Any, StatusId: SelectedStatus?.Id ?? 0,
        ServiceId: SelectedService?.Id ?? 0, WithChildren: WithChildren, TypeId: SelectedType?.Id ?? 0,
        CreatedFrom: CreatedFrom.Trim(), CreatedTo: CreatedTo.Trim(), ChangedFrom: ChangedFrom.Trim(), ChangedTo: ChangedTo.Trim(),
        ClosedFrom: ClosedFrom.Trim(), ClosedTo: ClosedTo.Trim(),
        SavedFilterId: SelectedSaved?.Id ?? 0, IncludeArchived: IncludeArchived,
        // не число — то же, что число вне пределов: текст ошибки один, у KnowledgeExport.InvalidLimit
        Limit: ExportLimit);

    private void ApplyFilter(SearchFilter f)
    {
        _applying = true;
        try { FillForm(f); }
        finally { _applying = false; }
        _wanted = f;
        FillReferences();   // не только выбрать: сервис, скрытый «частью названия», должен снова стоять в списке
    }

    /// <summary>У исполнителя «Я» стоит по умолчанию, а условия склеиваются по «И»: «Я» у наблюдателя его снимает — иначе нашлись
    /// бы заявки, где я и то и другое. Оба «Я» — только руками (или из запомненного).</summary>
    partial void OnObserverMineChanged(bool value)
    {
        if (value && !_applying) Mine = false;
    }

    private void FillForm(SearchFilter f)
    {
        Words = f.Words ?? "";
        Mine = f.Mine;
        Executor = f.Executor ?? "";
        Creator = f.Creator ?? "";
        ObserverMine = f.ObserverMine;
        Observer = f.Observer ?? "";
        WithChildren = f.WithChildren;
        CreatedFrom = f.CreatedFrom ?? "";
        CreatedTo = f.CreatedTo ?? "";
        ChangedFrom = f.ChangedFrom ?? "";
        ChangedTo = f.ChangedTo ?? "";
        ClosedFrom = f.ClosedFrom ?? "";
        ClosedTo = f.ClosedTo ?? "";
        IncludeArchived = f.IncludeArchived;
        Limit = f.Limit.ToString(CultureInfo.InvariantCulture);
    }

    /// <summary>Выбрать в списках то, что в _wanted; чего в списке нет (удалили, не загрузилось), — «любой».</summary>
    private void SelectWanted()
    {
        var f = _wanted;
        var was = _filling;
        _filling = true;
        try
        {
            SelectedStatus = StatusChoices.FirstOrDefault(c => c.Kind == f.Status && (f.Status != SearchStatus.One || c.Id == f.StatusId))
                ?? StatusChoices.FirstOrDefault();
            SelectedService = ServiceChoices.FirstOrDefault(c => c.Id == f.ServiceId) ?? ServiceChoices.FirstOrDefault();
            SelectedType = TypeChoices.FirstOrDefault(c => c.Id == f.TypeId) ?? TypeChoices.FirstOrDefault();
            SelectedSaved = SavedChoices.FirstOrDefault(c => c.Id == f.SavedFilterId) ?? SavedChoices.FirstOrDefault();
        }
        finally { _filling = was; }
    }

    [RelayCommand]
    private void Clear()
    {
        ServiceSearch = "";
        ApplyFilter(new SearchFilter());
        IsStale = true;   // условия сброшены, а список на экране — по прежним
        Message = "";
    }

    // ---------- поиск ----------

    // свой отмена-и-заново через _lookup: пока идёт один поиск, команда принимает следующий (по умолчанию — нет)
    [RelayCommand(AllowConcurrentExecutions = true)]
    private async Task Search()
    {
        // флаг «быстрого» поиска расходуется первым делом: иначе при ненастроенном API он дожил бы до чужого поиска
        var remember = !_skipRemember;
        _skipRemember = false;
        _lookup?.Cancel();
        if (_intraservice is not { } client)
        {
            Message = "API не настроен: трей → Настройки…";
            return;
        }

        var cts = _lookup = new CancellationTokenSource();
        ClearResults();
        IsBusy = true;
        Message = "ищу…";
        Warning = "";
        try
        {
            // справочники: ни разу не пробовали — читаем; не вышло со статусами, а «закрытые» и «открытые» без них не собрать, —
            // пробуем снова (сеть могла вернуться); остальное окно перечитает при следующем открытии
            if (!_referencesTried || (_statuses is null && SelectedStatus is { Kind: SearchStatus.Closed or SearchStatus.Open }))
                await LoadReferencesAsync(client);
            if (cts.IsCancellationRequested) return;
            var filter = CurrentFilter();
            var (resolved, error) = await TicketSearch.ResolveAsync(client, filter, _statuses ?? Array.Empty<IntraserviceStatus>(),
                _services ?? Array.Empty<IntraserviceRef>(), _settings.ClosedNames(), cts.Token);
            if (cts.IsCancellationRequested) return; // ответ пришёл, но ищут уже другое
            if (resolved is null)
            {
                Message = error;
                return;
            }
            _last = resolved;
            _page = 0;
            // пока разбирались с именами, условия могли поменять: «устарел» — по сравнению с теми, по которым ищем
            IsStale = CurrentFilter() with { Limit = filter.Limit } != filter;
            Matched = string.Join("\n", resolved.Notes);
            // вложенные берутся из списка сервисов, а он неполный или не загрузился — тех, кого в нём нет, в отборе нет: сказать
            if ((_servicesPartial || _services is null) && filter.ServiceId > 0 && filter.WithChildren)
                Matched += (Matched.Length > 0 ? "\n" : "") + (_services is null
                    ? "Список сервисов не загрузился: вложенные сервисы в поиск не вошли."
                    : "Список сервисов неполный: вложенные сервисы, которых в нём нет, в поиск не вошли.");
            if (remember)
            {
                Remember(filter);
                _quickMode = false;   // свои условия запомнены — возвращать при открытии больше нечего
            }
            ExportFoundCommand.NotifyCanExecuteChanged();
            await LoadPageAsync(client, cts);
        }
        catch (OperationCanceledException) { /* запустили новый поиск — старый результат не нужен */ }
        catch (Exception ex)
        {
            // команда асинхронная: неожиданное исключение из неё дошло бы до приложения и уронило его
            if (ReferenceEquals(_lookup, cts)) Message = $"Не удалось выполнить поиск: {ex.Message}";
        }
        finally
        {
            if (ReferenceEquals(_lookup, cts)) IsBusy = false;
        }
    }

    /// <summary>Ещё одна страница того же списка.</summary>
    [RelayCommand(AllowConcurrentExecutions = true)]
    private async Task ShowMore()
    {
        if (_intraservice is not { } client || _last is null || !HasMore) return;
        _lookup?.Cancel();
        var cts = _lookup = new CancellationTokenSource();
        IsBusy = true;
        try { await LoadPageAsync(client, cts); }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            if (ReferenceEquals(_lookup, cts)) Message = $"Не удалось загрузить ещё: {ex.Message}";
        }
        finally
        {
            if (ReferenceEquals(_lookup, cts)) IsBusy = false;
        }
    }

    private async Task LoadPageAsync(HttpIntraserviceClient client, CancellationTokenSource cts)
    {
        var r = await client.GetTasksAsync(_last!.Query, _page + 1, cts.Token, pageSize: PageSize, notFound: "ничего не найдено", detailed: true);
        if (cts.IsCancellationRequested) return;
        if (r.Error.Length > 0)
        {
            Message = r.Error;
            return;
        }

        _page++;
        var onBoard = _board.AllTickets.Where(t => t.IntraserviceId is not null).Select(t => t.IntraserviceId!.Value).ToHashSet();
        var shown = Results.Select(x => x.Id).ToHashSet();
        foreach (var f in r.Found)
            if (shown.Add(f.Id))   // список мог сдвинуться между страницами — заявка на стыке пришла бы дважды
                Results.Add(new FoundTicketViewModel(f, _settings.TicketUrl(f.Id)) { OnBoard = onBoard.Contains(f.Id) });

        Total = Math.Max(r.Total, Results.Count);
        HasMore = r.Found.Count > 0 && Results.Count < Total && Results.Count < MaxShown;
        _loaded += r.Found.Count;
        _outside += r.Found.Count(_last.Query.Outside);
        if (_outside > 0)
            Warning = $"Сервер вернул заявки {_last.Query.OutsideWords.Where} ({_outside} из {_loaded} загруженных): {_last.Query.OutsideWords.Which} он, похоже, не применил — в списке лишнее";
        Message = Results.Count == 0 ? "Ничего не найдено"
            : Total > Results.Count || HttpIntraserviceClient.Capped(Total) ? $"Найдено: {FoundNum(Total)} · показано {Num(Results.Count)}" + (Results.Count >= MaxShown ? " — уточните условия или выгрузите файлами" : "")
            : $"Найдено: {FoundNum(Total)}";
    }

    private void ClearResults()
    {
        Results.Clear();
        _last = null;
        _page = 0;
        _loaded = _outside = 0;
        Total = 0;
        HasMore = false;
        IsStale = false;
        Warning = "";
        Matched = "";
        SetSelection(Array.Empty<FoundTicketViewModel>(), null);
        ExportFoundCommand.NotifyCanExecuteChanged();
    }

    /// <summary>Условия — в settings.json: окно откроется с ними, выгрузка повторится тем же отбором. Номера из выпадающих
    /// списков берём из _wanted, а не из того, что сейчас выбрано: справочник мог не загрузиться, и тогда в списке только
    /// «любой» — запомненные сервис, тип и фильтр от этого стираться не должны.</summary>
    private void Remember(SearchFilter filter)
    {
        // «не больше, заявок» не число — прежнее запомненное: поиску это поле не мешает, а в файле ему нечего делать
        var limit = filter.Limit >= 0 ? filter.Limit : _settings.LastSearch?.Limit ?? 500;
        _settings.LastSearch = filter with { Status = _wanted.Status, StatusId = _wanted.StatusId, ServiceId = _wanted.ServiceId,
            TypeId = _wanted.TypeId, SavedFilterId = _wanted.SavedFilterId, Limit = limit };
        TrySave();
    }

    private void TrySave()
    {
        try { _settings.Save(App.DataDir); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { /* не запомнится — поиску не мешает */ }
    }

    // ---------- строки: выбор, просмотр ----------

    /// <summary>Выбрали строки списка (окно сообщает из SelectionChanged). Просмотр — самой последней из выбранных.</summary>
    public void SetSelection(IReadOnlyList<FoundTicketViewModel> rows, FoundTicketViewModel? focused)
    {
        _selected = rows;
        SelectedCount = rows.Count;
        var shown = focused is not null && rows.Contains(focused) ? focused : rows.LastOrDefault();
        _previewRun?.Cancel();
        if (shown is null)
        {
            IsPreviewBusy = false;
            PreviewTitle = "";
            PreviewText = "";
            return;
        }
        _ = ShowPreviewAsync(shown);
    }

    private async Task ShowPreviewAsync(FoundTicketViewModel row)
    {
        PreviewTitle = $"{row.DisplayNumber} {row.Title}";
        if (_intraservice is not { } client)
        {
            PreviewText = "";
            return;
        }
        var cts = _previewRun = new CancellationTokenSource();
        PreviewText = "";
        IsPreviewBusy = true;
        try
        {
            // проехали стрелкой по списку — на каждую строку запрос к общему серверу не шлём: ждём, не сменят ли выбор
            // (прочитанное недавно показывается сразу)
            if (CachedText(row) is null) await Task.Delay(PreviewDelay, cts.Token);
            var (text, error) = await TextOfAsync(client, row, cts.Token);
            if (cts.IsCancellationRequested) return;   // уже смотрят другую
            PreviewText = error.Length > 0 ? $"Не удалось прочитать заявку:\n{error}" : text;
        }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            if (ReferenceEquals(_previewRun, cts)) PreviewText = $"Не удалось прочитать заявку:\n{ex.Message}";
        }
        finally
        {
            if (ReferenceEquals(_previewRun, cts)) IsPreviewBusy = false;
        }
    }

    /// <summary>Недавно прочитанный текст заявки, пока она не менялась (по дате изменения из списка); без этой даты
    /// «не менялась» не доказать — null, читаем заново.</summary>
    private string? CachedText(FoundTicketViewModel row) =>
        row.Found.Changed is { } changed && _texts.TryGetValue(row.Id, out var known) && known.Changed == changed
            && DateTimeOffset.Now - known.At < TextTtl ? known.Text : null;

    /// <summary>Кто я и какие статусы закрытые — для роли и закрытий в тексте заявки, как в файлах автовыгрузки (кто я —
    /// у доски, раз за запуск). Не узнали — причина: просмотру и буферу она не помеха (текст без роли), а выгрузку
    /// останавливает — файл без роли сочли бы готовым, и роль в нём не появилась бы, пока заявка не изменится. Остановили,
    /// пока спрашивали, — без причины: выгрузка сама скажет «остановлено до начала».</summary>
    private async Task<(ExportContext Context, string Error)> ContextAsync(HttpIntraserviceClient client, CancellationToken ct)
    {
        try
        {
            var (me, error) = await _board.MeAsync(client, ct);
            return (new(me, _settings.ClosedNames(), _settings.KnowledgeAttachments), me is null ? error : "");
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { return (new(null, _settings.ClosedNames()), ""); }
    }

    /// <summary>Текст заявки для агента — тот же, что ляжет в файл. Прочитанное раз держим, пока заявка не менялась: просмотр
    /// и буфер обмена не ходят на сервер за тем же дважды.</summary>
    private async Task<(string Text, string Error)> TextOfAsync(HttpIntraserviceClient client, FoundTicketViewModel row, CancellationToken ct)
    {
        if (CachedText(row) is { } cached) return (cached, "");
        var (context, _) = await ContextAsync(client, ct);
        var (text, error) = await KnowledgeExport.BuildAsync(client, row.Found, row.Url, ct, context: context);
        if (error.Length == 0 && row.Found.Changed is { } stamp)
        {
            if (_texts.Count >= 60) _texts.Clear();
            _texts[row.Id] = (stamp, text, DateTimeOffset.Now);
        }
        return (text, error);
    }

    // ---------- действия над строками ----------

    [RelayCommand]
    private void AddToBoard(FoundTicketViewModel? row)
    {
        if (row is null || row.OnBoard) return;
        // «уже на доске» посчитано, когда пришли результаты, а окно живёт дальше: заявку могли добавить и мимо него
        if (_board.AllTickets.Any(t => t.IntraserviceId == row.Id)) { row.OnBoard = true; return; }
        // номер, ссылка и название известны — карточка строится из них напрямую, без разбора текста регулярками из настроек
        _board.AddKnown(row.Id, row.Url, row.Title, TicketPriority.Mid);
        row.OnBoard = true;
    }

    [RelayCommand]
    private void OpenInBrowser(FoundTicketViewModel? row)
    {
        if (row is null || row.Url.Length == 0) return;
        try { Process.Start(new ProcessStartInfo(row.Url) { UseShellExecute = true }); }
        catch (Exception ex) { WorkMessage = $"Не открыть в браузере: {ex.Message}"; }   // нет браузера по умолчанию — окно роняться не должно
    }

    // ---------- буфер обмена и файлы ----------

    private bool CanWork() => !IsWorking;
    private bool CanWorkOnSelected() => !IsWorking && SelectedCount > 0;
    private bool CanExportFound() => !IsWorking && _last is not null && !IsStale && Total > 0;

    /// <summary>Начало копирования или выгрузки: новый токен остановки и «занято».</summary>
    internal CancellationTokenSource BeginWork(string message)
    {
        var run = _work = new CancellationTokenSource();
        IsWorking = true;
        WorkMessage = message;
        return run;
    }

    private void EndWork(CancellationTokenSource run)
    {
        IsWorking = false;
        if (ReferenceEquals(_work, run)) _work = null;
        run.Dispose();
    }

    /// <summary>Ход выгрузки — в WorkMessage. Отчёты приходят в поток окна по порядку (Progress создаётся в нём и запоминает
    /// его контекст; самопроверка идёт так же, в одном потоке), но могут прийти и после итога: итог и «не занят» ставит
    /// FinishWork, после него отчёты игнорируются.</summary>
    internal Progress<string> ProgressInto(CancellationTokenSource run) =>
        new(m => { if (IsWorking && !run.IsCancellationRequested) WorkMessage = m; });

    /// <summary>Конец выгрузки: «не занят» и итог разом (см. ProgressInto).</summary>
    internal void FinishWork(CancellationTokenSource run, string message)
    {
        EndWork(run);
        WorkMessage = message;
    }

    /// <summary>Выбранные заявки — текстом в буфер обмена, одна за другой: вставить в чат с агентом.</summary>
    [RelayCommand(CanExecute = nameof(CanWorkOnSelected))]
    private async Task Copy()
    {
        if (_intraservice is not { } client) { WorkMessage = "API не настроен: трей → Настройки…"; return; }
        var rows = _selected.ToList();
        if (rows.Count > MaxCopy)
        {
            WorkMessage = $"В буфер — не больше {MaxCopy} заявок за раз: в чат больше не поместится. Для большего — выгрузка файлами.";
            return;
        }

        var run = BeginWork($"Готовлю текст: 0 из {rows.Count}…");
        try
        {
            var texts = new string?[rows.Count];
            var errors = new List<string>();
            var done = 0;
            using var gate = new SemaphoreSlim(4);   // по 4 запроса разом, как у F5: сервер общий
            // продолжения идут в потоке окна: SynchronizationContext захвачен (запущено командой из UI)
            await Task.WhenAll(rows.Select(async (row, i) =>
            {
                await gate.WaitAsync(run.Token);
                try
                {
                    var (text, error) = await TextOfAsync(client, row, run.Token);
                    if (error.Length > 0) errors.Add($"{row.DisplayNumber}: {error}"); else texts[i] = text;
                }
                finally
                {
                    gate.Release();
                    done++;
                    WorkMessage = $"Готовлю текст: {done} из {rows.Count}…";
                }
            }));

            var ready = texts.Where(t => t is not null).ToList();
            var failed = errors.Count > 0 ? $"\nНе прочитались: {errors.Count}. Первая ошибка — {errors[0]}" : "";
            if (ready.Count == 0) { WorkMessage = "Ничего не скопировано." + failed; return; }
            var all = string.Join("\n\n", ready);
            WorkMessage = ClipboardWatcher.TrySetText(all)
                ? $"В буфере обмена — заявок: {ready.Count}, {all.Length.ToString("N0", CultureInfo.CurrentCulture)} символов. Вставьте в чат." + failed
                : "Буфер обмена занят другой программой — нажмите «Копировать» ещё раз.";
        }
        catch (OperationCanceledException) { WorkMessage = "Остановлено, в буфер ничего не положено."; }
        catch (Exception ex) { WorkMessage = $"Не вышло: {ex.Message}"; }
        finally { EndWork(run); }
    }

    /// <summary>Всё найденное по этим условиям (не больше «Не больше, заявок»; 0 — все, сколько бы ни нашлось) — файлами в
    /// папку для базы знаний. Много заявок (ConfirmFrom и больше) — сначала вопрос: это часы работы и тысячи запросов.</summary>
    [RelayCommand(CanExecute = nameof(CanExportFound))]
    private async Task ExportFound()
    {
        if (_intraservice is not { } client || _last is not { } resolved) return;
        var limit = ExportLimit;
        if (KnowledgeExport.InvalidLimit(limit) is { } badLimit) { WorkMessage = badLimit; return; }
        if (FolderOrNull() is not { } dir) return;

        var found = Total;   // за время выгрузки можно искать снова: Total к концу — уже другого списка
        // сколько выгрузится самое большее: неизвестно (найдено «1 000+») — столько, сколько задано, а при 0 — сколько угодно
        var upTo = ExportCount(found, limit) ?? (limit == 0 ? int.MaxValue : limit);
        if (upTo >= ConfirmFrom && Confirm is { } ask && !ask(ConfirmTitle(found, limit), ConfirmText(found, limit, dir)))
        {
            WorkMessage = "Выгрузка отменена.";   // папка не запомнена: у автовыгрузки она прежняя
            return;
        }
        var run = BeginWork(KnowledgeExport.Starting);
        var progress = ProgressInto(run);
        var folderNote = "";
        try
        {
            var (context, meError) = await ContextAsync(client, run.Token);
            if (meError.Length > 0) { FinishWork(run, $"Выгрузка не начата: {meError}"); return; }
            var r = await WriteAsync(dir, started => KnowledgeExport.RunAsync(client, resolved.Query, limit, dir, _settings.TicketUrl, progress,
                run.Token, started, context), note => folderNote = note);
            FinishWork(run, Summary(r, "По отбору") + folderNote + FoundTail(found, limit));
        }
        catch (Exception ex) { FinishWork(run, Failure(ex, dir) + folderNote); }
        finally { EndWork(run); }
    }

    /// <summary>Хвост итога выгрузки найденного: предел меньше найденного — сколько найдено и сколько взято.</summary>
    internal static string FoundTail(int found, int limit) =>
        limit > 0 && limit < found ? $"\nВсего найдено {FoundNum(found)}, взяты первые {Num(limit)}: так задано в «Не больше, заявок» (0 — выгрузить все)." : "";

    /// <summary>Сколько выгрузится; null — неизвестно: найдено «1 000+» (Capped), а взять задано больше или все.</summary>
    private static int? ExportCount(int found, int limit) =>
        !HttpIntraserviceClient.Capped(found) ? (limit == 0 ? found : Math.Min(limit, found)) : limit is > 0 and var n && n <= found ? n : null;

    /// <summary>Заголовок вопроса перед большой выгрузкой.</summary>
    internal static string ConfirmTitle(int found, int limit) =>
        ExportCount(found, limit) is { } count ? $"Выгрузить заявок: {Num(count)}?"
        : limit == 0 ? "Выгрузить все найденные заявки?" : $"Выгрузить до {Num(limit)} заявок?";

    /// <summary>Текст вопроса перед большой выгрузкой: сколько, во что это выльется и что её можно остановить и продолжить.</summary>
    internal static string ConfirmText(int found, int limit, string dir) =>
        (ExportCount(found, limit) is { } count
            ? $"Найдено {FoundNum(found)}, будет выгружено {Num(count)}.\n\n"
              + $"На каждую заявку — один-два запроса к Интрасервису (по четыре разом), всего порядка {Num(count * 2)}. "
            : $"Найдено не меньше {Num(found)} — точнее сервер не считает. "
              + (limit == 0 ? "Будут выгружены все." : $"Будет выгружено не больше {Num(limit)}.") + "\n\n"
              + "На каждую заявку — один-два запроса к Интрасервису (по четыре разом). ")
        + "Это минуты, а на десятках тысяч заявок — часы; "
        + "не давайте компьютеру уснуть.\n\n"
        + "Остановить можно в любой момент и потом запустить снова с теми же условиями: уже выгруженные и не менявшиеся заявки пропускаются, выгрузка продолжится с того же места.\n\n"
        + $"Файлы лягут в {dir}\\{KnowledgeExport.TicketsFolder}\\<год-месяц>. Телефоны и почта из карточек людей в них не попадают.";

    /// <summary>Только выбранные в списке — файлами в ту же папку.</summary>
    [RelayCommand(CanExecute = nameof(CanWorkOnSelected))]
    private async Task ExportSelected()
    {
        if (_intraservice is not { } client) return;
        var rows = _selected.Select(r => r.Found).ToList();
        if (FolderOrNull() is not { } dir) return;

        var run = BeginWork(KnowledgeExport.Starting);
        var progress = ProgressInto(run);
        var folderNote = "";
        try
        {
            var (context, meError) = await ContextAsync(client, run.Token);
            if (meError.Length > 0) { FinishWork(run, $"Выгрузка не начата: {meError}"); return; }
            var r = await WriteAsync(dir, started => KnowledgeExport.ExportRowsAsync(client, rows, dir, _settings.TicketUrl, progress,
                run.Token, started: started, context: context), note => folderNote = note);
            FinishWork(run, Summary(r, "Выбрано") + folderNote);
        }
        catch (Exception ex) { FinishWork(run, Failure(ex, dir) + folderNote); }
        finally { EndWork(run); }
    }

    /// <summary>Выгрузка в папку dir — в пуле. Папку запоминает (RememberFolder) только выгрузка, что взяла очередь и правда
    /// пишет: остановили, пока ждала автовыгрузку, — настройки прежние и приписки нет. Запоминает — в потоке окна (настройки
    /// и их файл трогает и оно); noted — приписка к итогу.</summary>
    private async Task<ExportResult> WriteAsync(string dir, Func<Action, Task<ExportResult>> export, Action<string> noted)
    {
        var turn = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var exporting = Task.Run(() => export(() => turn.TrySetResult()));
        await Task.WhenAny(turn.Task, exporting);
        // не «кто первым»: выгрузка, начавшая писать, могла уже и кончиться — started подан до её конца, так что он виден.
        // RememberFolder не бросает — выгрузку окно дожидается всегда
        if (turn.Task.IsCompleted) noted(RememberFolder(dir));
        return await exporting;
    }

    /// <summary>Папка из поля — полный путь. null — путь не годится, причина уже в сообщении. Запоминает её RememberFolder —
    /// когда выгрузка и правда пошла.</summary>
    private string? FolderOrNull()
    {
        var dir = Folder.Trim();
        if (!Path.IsPathFullyQualified(dir))
        {
            WorkMessage = "Папка — полный путь, например D:\\Obsidian\\База\\Заявки";
            return null;
        }
        return dir;
    }

    /// <summary>Запомнить папку выгрузки в settings.json («knowledge» рядом с exe — пустой строкой, как её ни впиши: переедет
    /// вместе с exe). Что дописать к итогу: автовыгрузка теперь тоже пишет сюда (папка у них общая) — только если она идёт и
    /// её отметка у другой папки; пусто — нечего.</summary>
    private string RememberFolder(string dir)
    {
        var setting = AppSettings.SameFolder(dir, "", App.DataDir) ? "" : dir;
        var note = _settings.AutoExportClosed && _settings.AutoSyncMinutes > 0
            && !AppSettings.SameFolder(_settings.AutoExportDir ?? _settings.KnowledgeDir, setting, App.DataDir)
            ? "\nАвтовыгрузка теперь тоже пишет в эту папку (папка у них общая) и начнёт здесь с недели назад." : "";
        _settings.KnowledgeDir = setting;
        try { _settings.Save(App.DataDir); }
        catch (Exception ex)   // не только ввод-вывод: пароль при записи шифруется (DPAPI); бросать посреди выгрузки нельзя
        {
            note += $"\nНастройки не сохранились ({ex.Message}): новая папка пока только в памяти — после перезапуска она останется, только если настройки до того сохранятся.";
        }
        return note;
    }

    [RelayCommand(CanExecute = nameof(IsWorking))]
    private void Stop()
    {
        _work?.Cancel();
        WorkMessage = "Останавливаю — дописываю начатое…";
    }

    [RelayCommand]
    private void OpenFolder()
    {
        var dir = Folder.Trim();
        if (!Path.IsPathFullyQualified(dir)) return;
        try
        {
            Directory.CreateDirectory(dir);
            Process.Start(new ProcessStartInfo(dir) { UseShellExecute = true });
        }
        catch (Exception ex) { WorkMessage = $"Не открыть папку: {ex.Message}"; }
    }

    private static string Failure(Exception ex, string dir) => ex is IOException or UnauthorizedAccessException
        ? $"Не удалось записать в папку {dir}:\n{ex.Message}"
        : $"Выгрузка сорвалась: {ex.Message}";

    /// <summary>Итог выгрузки для строки под кнопками: «Готово» или «Не закончено» (остановили, прервалась — повтор продолжит).</summary>
    internal static string Summary(ExportResult r, string what) =>
        r.Found == 0 ? (r.Error.Length > 0 ? r.Error : "Под отбор не попало ни одной заявки.")
        : (r.Complete ? $"Готово. {what} — {Num(r.Found)}" : $"Не закончено. {what}, обработано — {Num(r.Found)}")
          + $": новых файлов {Num(r.Created)}, обновлено {Num(r.Updated)}, без изменений {Num(r.Unchanged)}."
          // без догадок о причине и средстве: не прочиталась, сервер отказал, файл занят или не пишется — повтор чинит одно и
          // не чинит другое; что случилось, говорит сама первая ошибка
          + (r.Failed > 0 ? $"\nНе выгружены: {Num(r.Failed)} — повторная выгрузка попробует их снова. Первая ошибка — {r.FirstError}" : "")
          + (r.Error.Length > 0 ? $"\n{r.Error}" : "");
}
