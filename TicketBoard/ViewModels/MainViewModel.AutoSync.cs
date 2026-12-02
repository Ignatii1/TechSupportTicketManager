using System.Windows.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using TicketBoard.Models;
using TicketBoard.Services;

namespace TicketBoard.ViewModels;

/// <summary>Чем кончился заход автообновления: не начинался (идёт импорт, F5 или прошлый заход; нет API), дошёл до конца,
/// не удался («не удалось обновить») или брошен (сменили учётную запись или выключили — итог не применён). Таймеру всё
/// равно; самопроверка доски (BoardCheck) сверяет его с ожидаемым.</summary>
internal enum AutoSyncOutcome { Skipped, Done, Failed, Dropped }

/// <summary>Автообновление: раз в AutoSyncMinutes тихо делает то же, что импорт и F5, только без окон. Новые заявки на
/// меня — во «Входящие», статусы — на карточки, о закрытых — уведомление; по щелчку — тот же вопрос, что у F5; новые
/// чужие комментарии — бейдж на карточке и уведомление; снова открытые из «Готово» — обратно во «Входящие»; переданные
/// другим — уведомление. В «Готово» сам ничего не переносит и в Интрасервис не пишет.</summary>
public sealed partial class MainViewModel
{
    /// <summary>Уведомление в трее: заголовок, текст и что сделать по щелчку (App сначала открывает доску).</summary>
    public event Action<string, string, Action?>? Notify;

    /// <summary>Запись в errors.log — App подставляет свой AppendLog.</summary>
    public Action<string>? Log { get; set; }

    /// <summary>Итог последнего автообновления для заголовка доски: «обновлено 12:05» (и сколько карточек закрыты в
    /// Интрасервисе, но не в «Готово») или «не удалось обновить».</summary>
    [ObservableProperty, NotifyPropertyChangedFor(nameof(BoardTitle))] private string _autoSyncState = "";

    private DispatcherTimer? _autoSyncTimer;
    private bool _autoSyncing;
    private string _autoSyncError = "";   // в лог — только новая ошибка, а не одна и та же каждые 5 минут
    private DateTimeOffset? _autoSyncAt;              // последний удачный заход; null — заголовок не про «обновлено»
    private HashSet<string> _autoSyncClosed = new();  // закрытые статусы с того захода — для счётчика в заголовке

    /// <summary>ponytail: карточки, выпавшие из списка моих открытых, перечитываются по одной — не больше стольких за раз,
    /// по кругу. Чужих заявок на доске станут десятки — перейти на один список по номерам.</summary>
    private const int AutoSyncRecheckLimit = 20;

    /// <summary>Когда автообновление последний раз пробовало перечитать заявку (номер → время). Очередь — по попыткам, а не
    /// по LastSyncAt: удалённая на сервере заявка не перечитается никогда и иначе вечно стояла бы первой, оттесняя другие.</summary>
    private readonly Dictionary<int, DateTimeOffset> _rechecked = new();

    /// <summary>Номера, чей сбой перечитывания уже в логе: пишем, когда заявка начала сбоить, а не каждый заход.</summary>
    private readonly HashSet<int> _recheckFailed = new();

    /// <summary>ponytail: переписку перечитываем только у заявок, чей Changed сдвинулся, — не больше стольких за заход,
    /// по 4 разом, остальные — в следующий. Меняющихся за 5 минут заявок станут десятки — поднять.</summary>
    private const int AutoSyncCommentLimit = 10;

    /// <summary>Номера, чья ошибка чтения переписки уже в логе, — как _recheckFailed.</summary>
    private readonly HashSet<int> _commentsFailed = new();

    /// <summary>Когда последний раз пробовали прочитать переписку заявки (номер → время) — очередь по попыткам, как у
    /// _rechecked: заявка, чья переписка не читается (403, удалена), иначе вечно стояла бы первой и загораживала остальные.</summary>
    private readonly Dictionary<int, DateTimeOffset> _commentsTried = new();

    /// <summary>В списке заявок нет Changed — новые комментарии не отследить; в лог об этом — раз за запуск.</summary>
    private bool _noChangedLogged;

    /// <summary>Показать заявку на доске — по щелчку на уведомлении: MainWindow выделяет карточку в колонке.</summary>
    public event Action<Ticket>? RevealRequested;

    /// <summary>Из ApplySettings: включить, выключить или сменить период. Первый заход — вскоре после запуска.</summary>
    private void ApplyAutoSync()
    {
        _autoSyncTimer ??= NewAutoSyncTimer();
        _autoSyncTimer.Stop();
        if (_settings.AutoSyncMinutes <= 0 || _intraservice is null) { (_autoSyncAt, AutoSyncState) = (null, ""); return; }
        _autoSyncTimer.Interval = TimeSpan.FromSeconds(15);
        _autoSyncTimer.Start();
    }

    private DispatcherTimer NewAutoSyncTimer()
    {
        var timer = new DispatcherTimer();
        timer.Tick += async (_, _) =>
        {
            timer.Interval = TimeSpan.FromMinutes(Math.Max(1, _settings.AutoSyncMinutes));
            await AutoSyncAsync();
            await AutoExportAsync();   // закрытые — в базу знаний, если включено
        };
        return timer;
    }

    /// <summary>Один заход автообновления; по таймеру. internal и с исходом — самопроверка доски (BoardCheck) зовёт его
    /// напрямую и сверяет, чем он кончился.</summary>
    internal async Task<AutoSyncOutcome> AutoSyncAsync()
    {
        // ручные импорт и F5 идут со своими окнами — не мешаем; прошлый заход ещё идёт — тоже
        if (_autoSyncing || IsImporting || IsRefreshing || _intraservice is not { } client) return AutoSyncOutcome.Skipped;
        _autoSyncing = true;
        var account = _settings.AccountKey;
        try
        {
            var mine = await FetchMyOpenAsync(client);
            if (!StillCurrent(account)) return AutoSyncOutcome.Dropped;
            if (mine.Rows.Count == 0 && mine.Error.Length > 0) { AutoSyncFailed(mine.Error); return AutoSyncOutcome.Failed; }
            var now = DateTimeOffset.Now;
            var listed = new Dictionary<int, IntraserviceFound>();
            foreach (var f in mine.Rows) listed.TryAdd(f.Id, f);
            var cards = AllTickets.Where(t => t.IntraserviceId is not null).ToList();

            // мои открытые, что уже на доске, — по общему правилу синхронизации (Apply). Жизненный цикл (снова открыли,
            // передали — AutoSyncRules.Track) только считаем: применяем в конце захода, см. ниже
            var lifecycle = new List<(Ticket Ticket, bool? Assigned, Lifecycle Event)>();
            foreach (var t in cards)
                if (listed.TryGetValue(t.IntraserviceId!.Value, out var f))
                {
                    Apply(t, f.Id, AsTask(f));
                    var (assigned, happened) = AutoSyncRules.Track(t.AssignedToMe, listed: true, mine.Complete,
                        done: t.Status == TicketStatus.Done, closed: null);
                    lifecycle.Add((t, assigned, happened));
                }
            if (!_noChangedLogged && mine.Rows.Count > 0 && mine.Rows.All(f => f.Changed is null))
            {
                _noChangedLogged = true;
                Log?.Invoke("Автообновление: в списке заявок нет поля Changed — новые комментарии не отслеживаются");
            }

            // новые — во «Входящие», кроме удалённых с доски и открытых до первого автообновления (их приносит импорт)
            var onBoard = cards.Select(t => t.IntraserviceId!.Value).ToHashSet();
            var skip = AutoSyncSkip(listed.Keys, onBoard, mine.Complete);
            var inbox = ColumnFor(TicketStatus.Inbox);
            var added = new List<Ticket>();
            foreach (var id in AutoSyncRules.ToAdd(listed.Keys, onBoard, skip))
            {
                var t = NewCard(listed[id], now);
                t.MarkAppear();
                inbox.Items.Insert(0, t);
                added.Add(t);
            }
            if (added.Count > 0) ScheduleSave();

            // выпали из моих открытых — закрыты, переданы другому или вовсе не мои: перечитываем по одной, по кругу
            // попыток (сбойная не встанет во главе навсегда); среди равных — только что выпавшие из моих, чтобы
            // «закрыли» или «передали» узнать сразу
            var recheck = cards.Where(t => t.Status != TicketStatus.Done && !listed.ContainsKey(t.IntraserviceId!.Value))
                .OrderBy(t => _rechecked.GetValueOrDefault(t.IntraserviceId!.Value, DateTimeOffset.MinValue))
                .ThenByDescending(t => mine.Complete && t.AssignedToMe == true)   // среди равных (после запуска все равны)
                .ThenBy(t => t.LastSyncAt ?? DateTimeOffset.MinValue)
                .Take(AutoSyncRecheckLimit).ToList();
            foreach (var t in recheck) _rechecked[t.IntraserviceId!.Value] = now;
            var before = recheck.ToDictionary(t => t, t => t.ExternalStatus ?? "");
            var (fresh, failed) = await RecheckAsync(client, recheck);
            if (!StillCurrent(account)) return AutoSyncOutcome.Dropped;
            LogRecheckFailures(fresh, failed);

            // о закрытой — уведомление один раз, когда статус стал закрытым (в том числе пока компьютер был выключен), а
            // не каждый заход, пока она висит закрытой; пропустили его — остаётся счётчик в заголовке. Идёт F5 — он
            // спрашивает о них сам. Сам ничего не переносит
            var closedNow = IsRefreshing ? new List<Ticket>()
                : ClosedToMove(fresh, mine.Closed).Where(t => !mine.Closed.Contains(before[t])).ToList();

            // выпавшие из моих открытых: закрыли или передали — по тем, что перечитаны сейчас; статус без названия
            // (заглушка «статус N») ничего не решает
            var freshSet = fresh.ToHashSet();
            foreach (var t in cards.Where(t => !listed.ContainsKey(t.IntraserviceId!.Value)))
            {
                bool? closed = freshSet.Contains(t) && HttpIntraserviceClient.IsResolvedStatus(t.ExternalStatus)
                    ? mine.Closed.Contains(t.ExternalStatus!) : null;
                var (assigned, happened) = AutoSyncRules.Track(t.AssignedToMe, listed: false, mine.Complete,
                    done: t.Status == TicketStatus.Done, closed);
                lifecycle.Add((t, assigned, happened));
            }

            var commented = await CheckCommentsAsync(client, cards, account, mine.Me);
            if (!StillCurrent(account)) return AutoSyncOutcome.Dropped;

            // жизненный цикл — только теперь, когда заход точно дойдёт до уведомления: оборвись он раньше (ошибка,
            // сменили учётную запись), следующий увидит те же переходы заново, а не потеряет их вместе с уведомлением
            var onBoardNow = AllTickets.ToHashSet();
            var reopened = new List<Ticket>();
            var reassigned = new List<Ticket>();
            foreach (var (t, assigned, happened) in lifecycle)
            {
                t.AssignedToMe = assigned;
                if (!onBoardNow.Contains(t)) continue;   // пока шли запросы, карточку удалили
                // снова открыта — обратно во «Входящие», как новое назначение; уже вынули из «Готово» сами — не трогаем
                if (happened == Lifecycle.Reopened && t.Status == TicketStatus.Done) reopened.Add(t);
                // «больше не на вас» о том, что пока шли запросы убрали в «Готово», — лишнее
                else if (happened == Lifecycle.Reassigned && t.Status != TicketStatus.Done) reassigned.Add(t);
            }
            foreach (var t in reopened) MoveTicket(t, inbox, afterMove: false);

            // ответил инициатор, а карточка ждёт ответа — снова «В работе» (так решил пользователь, 2026-10-02); комментарий
            // коллеги или системы её не трогает — только значок. Только заявки из моего открытого списка этого захода:
            // закрытую («спасибо, можно закрывать») и переданную не трогаем, а статус на карточке мог и устареть — переписку
            // отложенной проверки читают и у заявок, которых в этом заходе не перечитывали. Колонка — на конец захода: пока
            // шли запросы, карточку могли перенести руками
            var answered = new List<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)>();
            var otherComments = new List<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)>();
            foreach (var c in commented)
            {
                var t = c.Ticket;
                if (t.Status == TicketStatus.Waiting && onBoardNow.Contains(t) && listed.ContainsKey(t.IntraserviceId!.Value)
                    && AutoSyncRules.RequesterReply(c.Comments, t.Creator) is { } reply)
                    answered.Add((t, c.Comments.OrderBy(e => ReferenceEquals(e, reply) ? 0 : 1).ToList()));   // ответ — первой строкой
                else otherComments.Add(c);
            }
            var inProgress = ColumnFor(TicketStatus.InProgress);
            foreach (var (t, _) in answered) MoveTicket(t, inProgress, afterMove: false);
            if (reopened.Count > 0 || answered.Count > 0) AfterMove();
            NotifyChanges(new(added, closedNow, otherComments, answered, reopened, reassigned), mine.Closed, mine.Me);

            if (mine.Error.Length > 0)
            {
                AutoSyncFailed(mine.Error);   // пришли не все страницы — что пришло, уже разобрано
                return AutoSyncOutcome.Failed;
            }
            (_autoSyncError, _autoSyncAt, _autoSyncClosed) = ("", now, mine.Closed);
            ShowAutoSyncState();
            return AutoSyncOutcome.Done;
        }
        catch (Exception ex)
        {
            AutoSyncFailed(ex.ToString());   // по таймеру: ни окон, ни падений — заголовок и лог
            return AutoSyncOutcome.Failed;
        }
        finally { _autoSyncing = false; }
    }

    /// <summary>Пока шли запросы, сменили учётную запись (адрес, логин) или выключили автообновление — итог захода не
    /// применяем: данные не той учётной записи. Выключили — заголовок ApplyAutoSync уже очистил; сменили учётную запись —
    /// в нём до следующего захода (через 15 с) остаётся прежнее «обновлено». Просто сохранили настройки (хоткей, пароль) —
    /// заход доводим: иначе он терял бы уведомления о том, что уже записал на карточки.</summary>
    private bool StillCurrent(string account) =>
        _intraservice is not null && _settings.AccountKey == account && _settings.AutoSyncMinutes > 0;

    /// <summary>Новые комментарии в заявках на доске. Changed сдвинулся с прошлой проверки — перечитываем переписку и
    /// пересчитываем бейдж (правило — AutoSyncRules.Unread); первая встреча с заявкой — только отсчёт, без запроса.
    /// Возвращает заявки, где чужих комментариев прибавилось, с этими комментариями (свежие первыми) — для уведомления.</summary>
    private async Task<List<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)>> CheckCommentsAsync(
        HttpIntraserviceClient client, IReadOnlyList<Ticket> cards, string account, IntraserviceUser? me)
    {
        var due = new List<(Ticket Ticket, DateTimeOffset Changed)>();
        foreach (var t in cards)
        {
            if (t.ServerChanged is not { } changed || t.CommentsCheckedFor == changed) continue;
            if (t.CommentsCheckedFor is null)
            {
                t.CommentsSeenAt ??= AutoSyncRules.SeenFrom(changed);   // всё, что было до этого Changed, — прочитано
                t.CommentsCheckedFor = changed;
            }
            else due.Add((t, changed));
        }

        var news = new List<(Ticket, IReadOnlyList<IntraserviceEvent>)>();   // продолжения — в UI-потоке, без блокировок
        var now = DateTimeOffset.Now;
        // открытая в панели — первой: её переписку человек ждёт сейчас; остальные — по очереди, кого пробовали давнее
        var batch = due.OrderBy(d => d.Ticket != SelectedTicket)
            .ThenBy(d => _commentsTried.GetValueOrDefault(d.Ticket.IntraserviceId!.Value, DateTimeOffset.MinValue))
            .Take(AutoSyncCommentLimit).ToList();
        foreach (var d in batch) _commentsTried[d.Ticket.IntraserviceId!.Value] = now;
        using var gate = new SemaphoreSlim(4);
        await Task.WhenAll(batch.Select(async d =>
        {
            await gate.WaitAsync();
            try
            {
                if (!StillCurrent(account)) return;   // пока ждали очереди, сменили учётную запись — не ходим со старой
                var (t, n) = (d.Ticket, d.Ticket.IntraserviceId!.Value);
                var r = await client.GetLifetimeAsync(n);
                // пока шёл запрос, сменили учётную запись — ничего не записываем: это переписка не той учётной записи
                if (!StillCurrent(account)) return;
                if (r.Error.Length > 0)
                {
                    // CommentsCheckedFor прежний — в следующий заход попробуем снова; в лог — раз, пока не пройдёт
                    if (_commentsFailed.Add(n)) Log?.Invoke($"Автообновление: не удалось прочитать переписку #{n}: {r.Error}");
                    return;
                }
                _commentsFailed.Remove(n);
                var rows = ToRows(r.Events);
                _commentCache[n] = (rows, r.HasMore, DateTimeOffset.Now);   // панель покажет свежую без запроса
                var before = t.UnreadComments;
                var (count, seen, unread) = AutoSyncRules.Unread(r.Events, t.CommentsSeenAt, me);
                (t.CommentsSeenAt, t.UnreadComments, t.CommentsCheckedFor) = (seen, count, d.Changed);
                // открыта в панели — показать сразу (из кэша), и свои комментарии тоже (непрочитанными они не бывают, а написать
                // их могли в браузере, пока заявка открыта здесь), но прочитанной не считать: активное окно ещё не значит,
                // что человек у экрана. Погасит значок его действие на доске (MarkCommentsSeen), уведомление — всегда.
                // Переписка та же (поменяли поле) — панель не перестраивается: прокрутка и выделение целы
                if (SelectedTicket == t && !Comments.SequenceEqual(rows)) LoadComments(t, markSeen: false);
                // открытую в панели — и саму карточку: с комментарием часто приходит скриншот. Панель закрыта — её никто не видит:
                // карточка только перестаёт быть свежей, прочтётся, когда панель откроют
                if (SelectedTicket == t)
                {
                    if (IsPanelOpen) RereadOpenCard(t);
                    else t.CardReadAt = null;
                }
                if (count > before && AllTickets.Contains(t)) news.Add((t, unread.Take(count - before).ToList()));
            }
            finally { gate.Release(); }
        }));
        return news;
    }

    /// <summary>Что изменилось за заход — для одного общего уведомления. Answered — ответ инициатора вернул карточку из
    /// «Ждёт ответа» «В работу» (в Commented этих заявок нет).</summary>
    private sealed record AutoSyncNews(IReadOnlyList<Ticket> Added, IReadOnlyList<Ticket> Closed,
        IReadOnlyList<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)> Commented,
        IReadOnlyList<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)> Answered,
        IReadOnlyList<Ticket> Reopened, IReadOnlyList<Ticket> Reassigned);

    /// <summary>Одно уведомление на заход: у Windows щелчок приходит без указания, по какому уведомлению, — два подряд
    /// перепутали бы действия. Разделы — в порядке важности щелчка: закрытые (вопрос F5 о переносе), ответы инициаторов,
    /// новые комментарии, снова открытые, переданные, новые (показать заявку). App перед этим открывает доску.</summary>
    private void NotifyChanges(AutoSyncNews n, HashSet<string> closedNames, IntraserviceUser? me)
    {
        // сколько · заголовок для одной · для нескольких · кратко в общий заголовок · текст · что сделает щелчок
        var sections = new List<(int Count, string One, string Many, string Short, string Text, Action? Click)>();
        if (n.Closed.Count > 0)
            sections.Add((n.Closed.Count, "Заявка закрыта в Интрасервисе", $"Закрыты в Интрасервисе: {n.Closed.Count}",
                $"закрыты: {n.Closed.Count}", $"Щёлкните, чтобы перенести в «Готово»:\n{Titles(n.Closed)}",
                // к щелчку что-то могли уже перенести руками; идёт F5 — у него свой такой же вопрос
                () => { if (!IsRefreshing) AskMoveClosed(ClosedToMove(n.Closed, closedNames), ""); }));
        if (n.Answered.Count > 0)
            sections.Add((n.Answered.Count, $"Ответ инициатора в {n.Answered[0].Ticket.DisplayNumber}",
                $"Ответили инициаторы: {n.Answered.Count}", $"ответили: {n.Answered.Count}",
                $"Снова «В работе»:\n{CommentLines(n.Answered)}", () => Reveal(n.Answered[0].Ticket)));
        if (n.Commented.Count > 0)
            sections.Add((n.Commented.Count, $"Новый комментарий в {n.Commented[0].Ticket.DisplayNumber}",
                $"Новые комментарии в заявках: {n.Commented.Count}", $"с комментариями: {n.Commented.Count}",
                CommentLines(n.Commented), () => Reveal(n.Commented[0].Ticket)));
        if (n.Reopened.Count > 0)
            sections.Add((n.Reopened.Count, "Заявку открыли снова", $"Открыты снова: {n.Reopened.Count}",
                $"открыты снова: {n.Reopened.Count}", $"Снова во «Входящих»:\n{Titles(n.Reopened)}", () => Reveal(n.Reopened[0])));
        if (n.Reassigned.Count > 0)
            sections.Add((n.Reassigned.Count, "Заявка больше не на вас", $"Больше не на вас: {n.Reassigned.Count}",
                $"не на вас: {n.Reassigned.Count}", Handovers(n.Reassigned, me), () => Reveal(n.Reassigned[0])));
        if (n.Added.Count > 0)
            sections.Add((n.Added.Count, "Новая заявка на вас", $"Новые заявки на вас: {n.Added.Count}", $"новые: {n.Added.Count}",
                (sections.Count > 0 ? "Новые: " : "") + Titles(n.Added), n.Added.Count == 1 ? () => Reveal(n.Added[0]) : null));
        if (sections.Count == 0) return;

        var title = sections.Count == 1 ? (sections[0].Count == 1 ? sections[0].One : sections[0].Many)
            : "Заявки — " + string.Join(" · ", sections.Select(s => s.Short));
        // что сделает щелчок — первым разделом: длинный текст обрезается с конца
        Notify?.Invoke(title, string.Join("\n", sections.Select(s => s.Text)), sections.Select(s => s.Click).FirstOrDefault(c => c is not null));
    }

    /// <summary>До трёх строк списка и «…и ещё N»: у Windows под весь текст уведомления 255 символов.</summary>
    private static string Lines<T>(IReadOnlyList<T> list, Func<T, string> line) =>
        string.Join("\n", list.Take(3).Select(line)) + (list.Count > 3 ? $"\n…и ещё {list.Count - 3}" : "");

    /// <summary>«#123 Название».</summary>
    private static string Titles(IReadOnlyList<Ticket> list) => Lines(list, t => $"{t.DisplayNumber} {OneLine(t.Title, 60)}");

    /// <summary>«#123 Название → теперь: Иванов И.» — кому перешли заявки.</summary>
    private static string Handovers(IReadOnlyList<Ticket> list, IntraserviceUser? me) =>
        Lines(list, t => $"{t.DisplayNumber} {OneLine(t.Title, 40)} → теперь: {WhoNow(t, me)}");

    /// <summary>Кто теперь на заявке: исполнители (и группа), а без них — группа: вернули в очередь группы — тоже ответ.
    /// Себя не называем: раз передали, «я» в исполнителях — только не освежённое поле (сервер его не прислал).</summary>
    internal static string WhoNow(Ticket t, IntraserviceUser? me)
    {
        var others = (t.Executors ?? "").Split(',', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries)
            .Where(name => me is null || !AutoSyncRules.SameName(name, me.Name)).ToList();
        var group = string.IsNullOrWhiteSpace(t.ExecutorGroup) ? null : $"группа «{t.ExecutorGroup}»";
        return others.Count > 0 ? string.Join(", ", others) + (group is null ? "" : $" ({group})") : group ?? "—";
    }

    /// <summary>Выбрать заявку и открыть панель; MainWindow выделит карточку. Пока висело уведомление, её могли удалить.</summary>
    private void Reveal(Ticket t)
    {
        if (!AllTickets.Contains(t)) return;
        SelectedTicket = t;
        IsPanelOpen = true;
        RevealRequested?.Invoke(t);
        MarkCommentsSeen();   // щёлкнули по уведомлению — это и есть «посмотрел», даже если карточка уже была открыта
    }

    /// <summary>Самый свежий новый комментарий каждой заявки: «#123 Иванов: текст…».</summary>
    private static string CommentLines(IReadOnlyList<(Ticket Ticket, IReadOnlyList<IntraserviceEvent> Comments)> commented) =>
        Lines(commented, c => $"{c.Ticket.DisplayNumber} {c.Comments[0].Author}: {OneLine(c.Comments[0].Comment!, 80)}");

    /// <summary>Текст одной строкой, не длиннее max: переводы строк и повторные пробелы — в один пробел.</summary>
    internal static string OneLine(string s, int max)
    {
        var line = string.Join(" ", s.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries));
        return line.Length > max ? line[..max] + "…" : line;
    }

    /// <summary>Заголовок после удачного захода: когда обновлено и сколько карточек закрыты в Интрасервисе, но не в «Готово»
    /// и не оставлены — уведомление о них могли пропустить. Зовётся и после переносов и смены статусов (Recount),
    /// и после «Оставить» (AskMoveClosed), иначе сразу после F5 висело бы «закрыты: 2».</summary>
    private void ShowAutoSyncState()
    {
        if (_autoSyncAt is not { } at) return;
        var waiting = ClosedToMove(AllTickets.Where(t => t.IntraserviceId is not null), _autoSyncClosed).Count;
        AutoSyncState = $"обновлено {at:HH:mm}" + (waiting > 0 ? $" · закрыты в Интрасервисе: {waiting} — F5" : "");
    }

    private void AutoSyncFailed(string error)
    {
        (_autoSyncAt, AutoSyncState) = (null, "не удалось обновить");
        if (error == _autoSyncError) return;   // сервер лежит — одна запись в логе, а не каждые 5 минут
        _autoSyncError = error;
        Log?.Invoke($"Автообновление: {error}");
    }

    /// <summary>Не перечиталась — в лог со своей ошибкой, но по разу на заявку, пока она снова не перечитается: удалённая
    /// на сервере иначе писала бы в errors.log каждые 5 минут. Заголовок доски не трогаем — список моих открытых пришёл.</summary>
    private void LogRecheckFailures(IReadOnlyList<Ticket> fresh, IReadOnlyList<(int Id, string Error)> failed)
    {
        foreach (var t in fresh) _recheckFailed.Remove(t.IntraserviceId!.Value);
        var first = failed.Where(f => _recheckFailed.Add(f.Id)).ToList();
        if (first.Count > 0)
            Log?.Invoke("Автообновление: не удалось перечитать\n" + string.Join("\n", first.Select(f => $"#{f.Id}: {f.Error}")));
    }

    /// <summary>Номера, которые автообновление не добавляет (правило — AutoSyncRules.Skip); изменились — в settings.json.</summary>
    private HashSet<int> AutoSyncSkip(IReadOnlyCollection<int> listed, IReadOnlySet<int> onBoard, bool complete)
    {
        var saved = _settings.AutoSyncSkipIds;
        var (skip, persist) = AutoSyncRules.Skip(saved, listed, onBoard, complete);
        if (persist && (saved is null || !skip.SetEquals(saved))) SaveSkip(skip);
        return skip;
    }

    /// <summary>Карточку удалили с доски — автообновление не вернёт её, пока заявка открыта.</summary>
    private void SkipOnAutoSync(int id)
    {
        if (_settings.AutoSyncSkipIds is not { } saved || saved.Contains(id)) return;   // ещё не запускалось — первый запуск учтёт сам
        SaveSkip(saved.Append(id).ToHashSet());
    }

    /// <summary>Заявки вернули на доску руками (импорт, быстрое добавление) — автообновление снова их ведёт.
    /// settings.json — один раз на пачку и только если что-то поменялось.</summary>
    private void AllowAutoSync(IEnumerable<int> ids)
    {
        if (_settings.AutoSyncSkipIds is not { } saved) return;
        var skip = saved.ToHashSet();
        var count = skip.Count;
        skip.ExceptWith(ids);
        if (skip.Count < count) SaveSkip(skip);
    }

    private void SaveSkip(HashSet<int> skip)
    {
        _settings.AutoSyncSkipIds = skip.Order().ToArray();
        try { _settings.Save(App.DataDir); }
        catch (Exception ex) { Log?.Invoke($"Не удалось сохранить settings.json: {ex}"); }   // в памяти список верный — до следующего раза
    }
}
