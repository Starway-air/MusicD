using System.Collections.ObjectModel;
using System.Diagnostics;
using System.Text;
using System.Text.RegularExpressions;
using System.Text.Json;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Avalonia.Media;
using Avalonia.Platform.Storage;
using Avalonia.Threading;
using MusicDesk.Chksz;
using MusicDesk.Core;

namespace MusicDesk.App;

public sealed partial class MainWindow : Window
{
    private readonly HttpClient _httpClient = new() { Timeout = TimeSpan.FromSeconds(100) };
    private readonly WindowsCredentialStore _credentialStore = new();
    private readonly AppSettingsStore _settingsStore = new();
    private readonly ProviderCatalog _providerCatalog = new();
    private readonly SearchService _searchService;
    private readonly DownloadService _downloadService;
    private readonly AudioTagService _tagService = new();
    private readonly ObservableCollection<QueueJobViewModel> _jobs = [];
    private readonly ObservableCollection<AudioTagSnapshot> _libraryFiles = [];
    private readonly Dictionary<Guid, CancellationTokenSource> _jobTokens = [];
    private readonly Dictionary<Guid, DownloadRequest> _jobRequests = [];
    private readonly SemaphoreSlim _downloadSlots = new(3, 3);
    private AppSettings _settings = new();
    private CancellationTokenSource? _searchCancellation;
    private Song? _selectedSong;

    public MainWindow()
    {
        InitializeComponent();
        _downloadService = new DownloadService(_httpClient);
        _searchService = new SearchService(_providerCatalog);
        QueueItems.ItemsSource = _jobs;
        LibraryList.ItemsSource = _libraryFiles;
        Closed += OnWindowClosed;
        _ = InitializeAsync();
    }

    private async Task InitializeAsync()
    {
        try
        {
            _settings = await _settingsStore.LoadAsync();
            Directory.CreateDirectory(_settingsStore.PluginDirectory);
            var context = new PluginContext(_httpClient, _credentialStore, _settingsStore.AppDataDirectory);
            _providerCatalog.AddFactory(new ChkszProviderFactory(), context);
            var pluginErrors = _providerCatalog.LoadPlugins(_settingsStore.PluginDirectory, context);
            InitializeSettingsControls();
            RenderProviders();
            PluginStatus.Text = pluginErrors.Count == 0
                ? $"已加载 {_providerCatalog.Providers.Count} 个音乐来源插件和 {_providerCatalog.LyricsProviders.Count} 个歌词来源。"
                : string.Join("\n", pluginErrors);
            await RefreshConnectionStatusAsync();
        }
        catch (Exception exception)
        {
            ShowError("应用初始化失败", exception.Message);
        }
    }

    private void InitializeSettingsControls()
    {
        DownloadDirectoryBox.Text = _settings.DownloadDirectory;
        AutoTagCheck.IsChecked = _settings.AutoTagDownloads;
        MetadataModeBox.ItemsSource = new[] { new ModeChoice("写入音频内嵌标签", MetadataSaveMode.Embedded), new ModeChoice("另存 metadata.json", MetadataSaveMode.SidecarJson) };
        MetadataModeBox.SelectedItem = ((IEnumerable<ModeChoice>)MetadataModeBox.ItemsSource).First(choice => choice.Value == _settings.MetadataSaveMode);
        LyricsModeBox.ItemsSource = new[] { new LyricModeChoice("写入音频内嵌歌词", LyricSaveMode.Embedded), new LyricModeChoice("另存同名 .lrc", LyricSaveMode.SidecarLrc) };
        LyricsModeBox.SelectedItem = ((IEnumerable<LyricModeChoice>)LyricsModeBox.ItemsSource).First(choice => choice.Value == _settings.LyricSaveMode);
    }

    private void RenderProviders()
    {
        var items = _providerCatalog.Providers.Select(provider => new ProviderStatusItem(
            provider.Id,
            provider.DisplayName,
            string.Join("、", provider.Platforms.Select(PlatformLabel)),
            _settings.EnabledProviders.Contains(provider.Id, StringComparer.OrdinalIgnoreCase))).ToArray();
        ProvidersList.ItemsSource = items;
    }

    private async Task RefreshConnectionStatusAsync()
    {
        var key = await _credentialStore.GetAsync("chksz");
        var configured = !string.IsNullOrWhiteSpace(key) && key.StartsWith("chksz_", StringComparison.Ordinal);
        ConnectionText.Text = configured ? "API 凭据已配置" : "等待 API Key";
        ConnectionDot.Fill = configured ? Brush.Parse("#5BB47F") : Brush.Parse("#D79845");
        KeyStatus.Text = configured ? "已在 Windows 凭据管理器中保存。" : "尚未配置 API Key。";
    }

    private async void Search_Click(object? sender, RoutedEventArgs e) => await SearchAsync();

    private async void Keyword_KeyDown(object? sender, Avalonia.Input.KeyEventArgs e)
    {
        if (e.Key != Avalonia.Input.Key.Enter) return;
        e.Handled = true;
        await SearchAsync();
    }

    private async Task SearchAsync()
    {
        var keyword = KeywordBox.Text?.Trim() ?? "";
        if (keyword.Length == 0) { SearchStatus.Text = "请输入歌曲名或歌手。"; return; }

        var platforms = new List<string>();
        if (NeteaseCheck.IsChecked == true) platforms.Add("netease");
        if (QQCheck.IsChecked == true) platforms.Add("qq");
        if (KugouCheck.IsChecked == true) platforms.Add("kugou");
        if (platforms.Count == 0) { SearchStatus.Text = "至少选择一个搜索来源。"; return; }

        _searchCancellation?.Cancel();
        _searchCancellation?.Dispose();
        _searchCancellation = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        SearchButton.IsEnabled = false;
        SearchResultCount.Text = "正在搜索…";
        SearchStatus.Text = "";
        SelectedSongPanel.IsVisible = false;
        _selectedSong = null;
        try
        {
            var response = await _searchService.SearchAsync(
                _settings.EnabledProviders, platforms, keyword, _searchCancellation.Token);
            ResultsList.ItemsSource = response.Songs;
            SearchResultCount.Text = $"找到 {response.Songs.Count} 首歌曲";
            SearchStatus.Text = response.Failures.Count == 0
                ? "聚合搜索完成"
                : $"{response.Failures.Count} 个来源暂不可用";
            if (response.Failures.Count > 0)
                ToolTip.SetTip(SearchStatus, string.Join(Environment.NewLine, response.Failures.Select(f => $"{f.ProviderName} / {PlatformLabel(f.Platform)}: {f.Message}")));
        }
        catch (OperationCanceledException)
        {
            SearchResultCount.Text = "搜索已取消";
        }
        catch (Exception exception)
        {
            SearchResultCount.Text = "搜索未完成";
            SearchStatus.Text = exception.Message;
        }
        finally
        {
            SearchButton.IsEnabled = true;
        }
    }

    private void Results_SelectionChanged(object? sender, SelectionChangedEventArgs e)
    {
        _selectedSong = ResultsList.SelectedItem as Song;
        if (_selectedSong is null)
        {
            SelectedSongPanel.IsVisible = false;
            return;
        }

        SelectedSongTitle.Text = _selectedSong.Title;
        SelectedSongMeta.Text = $"{_selectedSong.Artist}{(_selectedSong.Album.Length > 0 ? " · " + _selectedSong.Album : "")} · {_selectedSong.SourceName}";
        QualityBox.ItemsSource = _selectedSong.Qualities;
        QualityBox.SelectedIndex = _selectedSong.Qualities.Count > 0 ? Math.Min(2, _selectedSong.Qualities.Count - 1) : -1;
        SelectedSongPanel.IsVisible = true;
    }

    private async void Download_Click(object? sender, RoutedEventArgs e)
    {
        if (_selectedSong is null || QualityBox.SelectedItem is not AudioQuality quality) return;
        var provider = _providerCatalog.Providers.FirstOrDefault(item => item.Id == _selectedSong.ProviderId);
        if (provider is null) { SearchStatus.Text = "所选来源插件未加载。"; return; }

        var song = _selectedSong;
        var job = new QueueJobViewModel
        {
            Title = song.Title,
            Details = $"{song.Artist} · {song.SourceName} · {quality.Name}",
            Status = "等待中",
            Message = "等待解析下载地址"
        };
        var cancellation = new CancellationTokenSource();
        _jobTokens[job.Id] = cancellation;
        _jobRequests[job.Id] = new DownloadRequest(provider, song, quality);
        _jobs.Insert(0, job);
        UpdateQueueCount();
        ShowPage(QueuePage);
        await RunDownloadJobAsync(provider, song, quality, job, cancellation.Token);
    }

    private async Task RunDownloadJobAsync(IMusicProvider provider, Song song, AudioQuality quality, QueueJobViewModel job, CancellationToken cancellationToken)
    {
        var acquired = false;
        try
        {
            job.Status = "排队中";
            job.Message = "等待下载任务槽位";
            await _downloadSlots.WaitAsync(cancellationToken);
            acquired = true;
            job.Status = "解析中";
            var descriptor = await provider.ResolveAsync(song, quality.Id, cancellationToken);
            LyricCandidate? selectedLyrics = null;
            if (_settings.AutoTagDownloads)
            {
                job.Message = "正在匹配歌词…";
                var candidates = new List<LyricCandidate>();
                foreach (var lyricProvider in _providerCatalog.LyricsProviders)
                {
                    try { candidates.AddRange(await lyricProvider.SearchLyricsAsync(song, cancellationToken)); }
                    catch (OperationCanceledException) { throw; }
                    catch { }
                }
                selectedLyrics = LyricSelector.Best(candidates);
                if (!string.IsNullOrWhiteSpace(selectedLyrics?.Text))
                    descriptor = descriptor with { EmbeddedLyrics = selectedLyrics.Text };
            }

            job.Status = "下载中";
            job.Message = "正在下载到本机…";
            var progress = new Progress<DownloadProgress>(value =>
            {
                job.IsIndeterminate = value.Percentage is null;
                if (value.Percentage is { } percentage) job.Progress = percentage;
                job.Message = FormatBytes(value.BytesReceived, value.TotalBytes);
            });
            var path = await _downloadService.DownloadAsync(descriptor, _settings.DownloadDirectory, progress, cancellationToken);

            string? tagWarning = null;
            if (_settings.AutoTagDownloads)
            {
                job.Status = "写入标签";
                try
                {
                    await SaveDownloadedMetadataAsync(path, descriptor, selectedLyrics, cancellationToken);
                }
                catch (Exception exception)
                {
                    tagWarning = exception.Message;
                }
            }

            job.Progress = 100;
            job.IsIndeterminate = false;
            job.CanCancel = false;
            job.Status = tagWarning is null ? "已完成" : "下载完成，标签未写入";
            job.Message = tagWarning is not null
                ? $"文件已保留；标签写入失败：{tagWarning}"
                : selectedLyrics is null && string.IsNullOrWhiteSpace(descriptor.EmbeddedLyrics)
                    ? $"文件已保存；没有找到歌词。{path}"
                    : path;
            _jobRequests.Remove(job.Id);
        }
        catch (OperationCanceledException)
        {
            job.Status = "已取消";
            job.Message = "下载任务已取消。";
            job.CanCancel = false;
            job.CanRetry = true;
        }
        catch (Exception exception)
        {
            job.Status = "失败";
            job.Message = exception.Message;
            job.CanCancel = false;
            job.CanRetry = true;
        }
        finally
        {
            _jobTokens.Remove(job.Id);
            if (acquired) _downloadSlots.Release();
            UpdateQueueCount();
        }
    }

    private async Task SaveDownloadedMetadataAsync(string path, DownloadDescriptor descriptor, LyricCandidate? lyrics, CancellationToken cancellationToken)
    {
        var lyricText = lyrics?.Text ?? descriptor.EmbeddedLyrics;
        byte[]? cover = null;
        var coverMimeType = "image/jpeg";
        if (descriptor.CoverUri is not null)
        {
            if (descriptor.CoverUri.Scheme is not ("http" or "https"))
                throw new InvalidOperationException("封面地址必须使用 HTTP 或 HTTPS。");
            using var response = await _httpClient.GetAsync(descriptor.CoverUri, cancellationToken);
            if (response.IsSuccessStatusCode)
            {
                cover = await response.Content.ReadAsByteArrayAsync(cancellationToken);
                coverMimeType = response.Content.Headers.ContentType?.MediaType ?? coverMimeType;
            }
        }
        if (_settings.MetadataSaveMode == MetadataSaveMode.SidecarJson && cover is { Length: > 0 })
        {
            var coverExtension = coverMimeType switch { "image/png" => ".png", "image/webp" => ".webp", _ => ".jpg" };
            await File.WriteAllBytesAsync(Path.ChangeExtension(path, $".cover{coverExtension}"), cover, cancellationToken);
        }

        var embeddedMetadata = _settings.MetadataSaveMode == MetadataSaveMode.Embedded;
        var metadata = new TrackMetadata(
            embeddedMetadata ? descriptor.Song.Title : "",
            embeddedMetadata ? descriptor.Song.Artist : "",
            embeddedMetadata ? descriptor.Song.Album : "",
            Lyrics: _settings.LyricSaveMode == LyricSaveMode.Embedded ? lyricText : null,
            CoverImage: cover,
            CoverMimeType: cover is null ? null : coverMimeType);
        if (_settings.MetadataSaveMode == MetadataSaveMode.Embedded || _settings.LyricSaveMode == LyricSaveMode.Embedded)
            _tagService.WriteFile(path, metadata);

        if (_settings.MetadataSaveMode == MetadataSaveMode.SidecarJson)
        {
            var sidecar = Path.ChangeExtension(path, ".metadata.json");
            var sidecarMetadata = new
            {
                metadata.Title,
                metadata.Artist,
                metadata.Album,
                metadata.AlbumArtist,
                metadata.Year,
                metadata.Genre,
                CoverFile = cover is { Length: > 0 } ? Path.GetFileName(Path.ChangeExtension(path, $".cover{(coverMimeType == "image/png" ? ".png" : coverMimeType == "image/webp" ? ".webp" : ".jpg")}")) : null
            };
            await File.WriteAllTextAsync(sidecar, JsonSerializer.Serialize(sidecarMetadata, new JsonSerializerOptions { WriteIndented = true }), cancellationToken);
        }
        if (_settings.LyricSaveMode == LyricSaveMode.SidecarLrc && !string.IsNullOrWhiteSpace(lyricText))
            await File.WriteAllTextAsync(Path.ChangeExtension(path, ".lrc"), lyricText, new UTF8Encoding(false), cancellationToken);
    }

    private void CancelDownload_Click(object? sender, RoutedEventArgs e)
    {
        if (sender is Button { Tag: Guid id } && _jobTokens.TryGetValue(id, out var source))
            source.Cancel();
    }

    private async void RetryDownload_Click(object? sender, RoutedEventArgs e)
    {
        if (sender is not Button { Tag: Guid id } || !_jobRequests.TryGetValue(id, out var request)) return;
        var job = _jobs.FirstOrDefault(item => item.Id == id);
        if (job is null) return;
        var cancellation = new CancellationTokenSource();
        _jobTokens[id] = cancellation;
        job.Status = "排队中";
        job.Message = "准备重试…";
        job.Progress = 0;
        job.IsIndeterminate = true;
        job.CanRetry = false;
        job.CanCancel = true;
        await RunDownloadJobAsync(request.Provider, request.Song, request.Quality, job, cancellation.Token);
    }

    private void ClearCompleted_Click(object? sender, RoutedEventArgs e)
    {
        foreach (var job in _jobs.Where(job => !_jobTokens.ContainsKey(job.Id)).ToArray())
        {
            _jobs.Remove(job);
            _jobRequests.Remove(job.Id);
        }
        UpdateQueueCount();
    }

    private async void AddFiles_Click(object? sender, RoutedEventArgs e)
    {
        var files = await StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "添加音乐文件",
            AllowMultiple = true,
            FileTypeFilter = [new FilePickerFileType("音乐文件") { Patterns = ["*.mp3", "*.flac", "*.m4a", "*.mp4", "*.ogg", "*.opus", "*.wav", "*.wma", "*.aiff"] }]
        });
        AddLibraryPaths(files.Select(file => file.TryGetLocalPath()).Where(path => path is not null).Cast<string>());
    }

    private async void AddFolder_Click(object? sender, RoutedEventArgs e)
    {
        var folders = await StorageProvider.OpenFolderPickerAsync(new FolderPickerOpenOptions { Title = "添加音乐文件夹", AllowMultiple = true });
        foreach (var folder in folders)
        {
            var path = folder.TryGetLocalPath();
            if (path is null) continue;
            var files = Directory.EnumerateFiles(path, "*", SearchOption.AllDirectories)
                .Where(IsSupportedAudioPath).Take(5000);
            AddLibraryPaths(files);
        }
    }

    private void AddLibraryPaths(IEnumerable<string> paths)
    {
        var known = _libraryFiles.Select(item => item.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var added = _tagService.ReadFiles(paths.Where(IsSupportedAudioPath).Where(File.Exists).Where(path => known.Add(path)));
        foreach (var item in added) _libraryFiles.Add(item);
        LibraryCount.Text = $"曲库中有 {_libraryFiles.Count} 个文件";
    }

    private void Library_SelectionChanged(object? sender, SelectionChangedEventArgs e)
    {
        var selected = LibraryList.SelectedItems?.Cast<AudioTagSnapshot>().ToArray() ?? [];
        LibrarySelectionHint.Text = selected.Length == 0
            ? "选择文件后编辑标签，或从搜索结果选择歌曲候选。"
            : $"已选择 {selected.Length} 个文件。勾选需要写入的字段。";
        if (selected.Length != 1) return;
        var item = selected[0];
        TagTitleBox.Text = item.Title;
        TagArtistBox.Text = item.Artist;
        TagAlbumBox.Text = item.Album;
        TagAlbumArtistBox.Text = item.AlbumArtist;
        TagGenreBox.Text = item.Genre;
        TagYearBox.Text = item.Year;
        TagTrackNumberBox.Text = item.TrackNumber > 0 ? item.TrackNumber.ToString() : "";
        TagLyricsBox.Text = item.Lyrics;
        ApplyTitle.IsChecked = false;
        ApplyArtist.IsChecked = false;
        ApplyAlbum.IsChecked = false;
        ApplyAlbumArtist.IsChecked = false;
        ApplyGenre.IsChecked = false;
        ApplyYear.IsChecked = false;
        ApplyTrackNumber.IsChecked = false;
        ApplyLyrics.IsChecked = false;
        TagStatus.Text = $"{Path.GetFileName(item.Path)} · {item.Format} · {(item.CanWrite ? "可编辑" : "无法读取标签")}";
    }

    private void ApplySearchCandidate_Click(object? sender, RoutedEventArgs e)
    {
        if (ResultsList.SelectedItem is not Song song)
        {
            TagStatus.Text = "先在搜索页面选择一首歌曲作为匹配候选。";
            return;
        }
        TagTitleBox.Text = song.Title;
        TagArtistBox.Text = song.Artist;
        TagAlbumBox.Text = song.Album;
        TagAlbumArtistBox.Text = "";
        TagGenreBox.Text = "";
        TagYearBox.Text = "";
        TagTrackNumberBox.Text = "";
        ApplyTitle.IsChecked = true;
        ApplyArtist.IsChecked = true;
        ApplyAlbum.IsChecked = !string.IsNullOrWhiteSpace(song.Album);
        ApplyAlbumArtist.IsChecked = false;
        ApplyGenre.IsChecked = false;
        ApplyYear.IsChecked = false;
        ApplyTrackNumber.IsChecked = false;
        ApplyLyrics.IsChecked = false;
        TagStatus.Text = $"候选来自 {song.SourceName}；逐字段勾选后写入。";
    }

    private async void SaveTags_Click(object? sender, RoutedEventArgs e)
    {
        var selected = LibraryList.SelectedItems?.Cast<AudioTagSnapshot>().ToArray() ?? [];
        if (selected.Length == 0) { TagStatus.Text = "请先选择一个或多个本地文件。"; return; }
        var fields = SelectedMetadataFields();
        if (fields.Count == 0)
        {
            TagStatus.Text = "至少勾选一个要写入的字段。";
            return;
        }

        var metadata = new TrackMetadata(
            ApplyTitle.IsChecked == true ? TagTitleBox.Text ?? "" : "",
            ApplyArtist.IsChecked == true ? TagArtistBox.Text ?? "" : "",
            ApplyAlbum.IsChecked == true ? TagAlbumBox.Text ?? "" : "",
            AlbumArtist: ApplyAlbumArtist.IsChecked == true ? TagAlbumArtistBox.Text ?? "" : "",
            Lyrics: ApplyLyrics.IsChecked == true ? TagLyricsBox.Text : null);
        if (ApplyYear.IsChecked == true && !int.TryParse(TagYearBox.Text, out _))
        {
            TagStatus.Text = "年份必须是有效数字。";
            return;
        }
        if (ApplyTrackNumber.IsChecked == true && (!int.TryParse(TagTrackNumberBox.Text, out var parsedTrack) || parsedTrack < 1))
        {
            TagStatus.Text = "曲目序号必须是大于 0 的整数。";
            return;
        }
        metadata = metadata with
        {
            Genre = ApplyGenre.IsChecked == true ? TagGenreBox.Text ?? "" : "",
            Year = ApplyYear.IsChecked == true ? TagYearBox.Text ?? "" : "",
            TrackNumber = ApplyTrackNumber.IsChecked == true && int.TryParse(TagTrackNumberBox.Text, out var trackNumber) ? trackNumber : null,
            FieldsToWrite = fields
        };
        var success = 0;
        var errors = new List<string>();
        foreach (var item in selected)
        {
            try
            {
                _tagService.WriteFile(item.Path, metadata);
                success++;
            }
            catch (Exception exception) { errors.Add($"{Path.GetFileName(item.Path)}: {exception.Message}"); }
        }

        var refreshed = _tagService.ReadFiles(selected.Select(item => item.Path)).ToDictionary(item => item.Path, StringComparer.OrdinalIgnoreCase);
        for (var index = 0; index < _libraryFiles.Count; index++)
            if (refreshed.TryGetValue(_libraryFiles[index].Path, out var item)) _libraryFiles[index] = item;
        TagStatus.Text = errors.Count == 0 ? $"已写入 {success} 个文件。" : $"成功 {success} 个，失败 {errors.Count} 个：{string.Join("；", errors.Take(3))}";
    }

    private async void SaveKey_Click(object? sender, RoutedEventArgs e)
    {
        var value = ApiKeyBox.Text?.Trim() ?? "";
        if (!Regex.IsMatch(value, "^chksz_[A-Za-z0-9._~-]+$", RegexOptions.CultureInvariant))
        {
            KeyStatus.Text = "Key 格式无效，应以 chksz_ 开头。";
            return;
        }
        try
        {
            await _credentialStore.SetAsync("chksz", value);
            ApiKeyBox.Text = "";
            KeyStatus.Text = "Key 已保存在 Windows 凭据管理器中。";
            await RefreshConnectionStatusAsync();
        }
        catch (Exception exception) { KeyStatus.Text = exception.Message; }
    }

    private async void DeleteKey_Click(object? sender, RoutedEventArgs e)
    {
        try
        {
            await _credentialStore.DeleteAsync("chksz");
            KeyStatus.Text = "已删除保存的 API Key。";
            await RefreshConnectionStatusAsync();
        }
        catch (Exception exception) { KeyStatus.Text = exception.Message; }
    }

    private async void BrowseDirectory_Click(object? sender, RoutedEventArgs e)
    {
        var folders = await StorageProvider.OpenFolderPickerAsync(new FolderPickerOpenOptions { Title = "选择下载目录", AllowMultiple = false });
        if (folders.Count > 0) DownloadDirectoryBox.Text = folders[0].TryGetLocalPath();
    }

    private async void SaveSettings_Click(object? sender, RoutedEventArgs e)
    {
        var directory = DownloadDirectoryBox.Text?.Trim();
        if (string.IsNullOrWhiteSpace(directory)) { KeyStatus.Text = "下载目录不能为空。"; return; }
        try
        {
            Directory.CreateDirectory(directory);
            _settings.DownloadDirectory = directory;
            _settings.AutoTagDownloads = AutoTagCheck.IsChecked == true;
            _settings.MetadataSaveMode = (MetadataModeBox.SelectedItem as ModeChoice)?.Value ?? MetadataSaveMode.Embedded;
            _settings.LyricSaveMode = (LyricsModeBox.SelectedItem as LyricModeChoice)?.Value ?? LyricSaveMode.Embedded;
            await _settingsStore.SaveAsync(_settings);
            PluginStatus.Text = "设置已保存。";
        }
        catch (Exception exception) { PluginStatus.Text = exception.Message; }
    }

    private async void ProviderToggle_Click(object? sender, RoutedEventArgs e)
    {
        if (sender is not CheckBox { Tag: string providerId } checkBox) return;
        if (checkBox.IsChecked == true)
        {
            if (!_settings.EnabledProviders.Contains(providerId, StringComparer.OrdinalIgnoreCase))
                _settings.EnabledProviders.Add(providerId);
        }
        else
        {
            _settings.EnabledProviders.RemoveAll(id => id.Equals(providerId, StringComparison.OrdinalIgnoreCase));
        }
        try { await _settingsStore.SaveAsync(_settings); }
        catch (Exception exception) { PluginStatus.Text = $"来源设置保存失败：{exception.Message}"; }
    }

    private void OpenPlugins_Click(object? sender, RoutedEventArgs e)
    {
        Directory.CreateDirectory(_settingsStore.PluginDirectory);
        Process.Start(new ProcessStartInfo("explorer.exe", $"\"{_settingsStore.PluginDirectory}\"") { UseShellExecute = true });
    }

    private void ShowSearch_Click(object? sender, RoutedEventArgs e) => ShowPage(SearchPage);
    private void ShowQueue_Click(object? sender, RoutedEventArgs e) => ShowPage(QueuePage);
    private void ShowLibrary_Click(object? sender, RoutedEventArgs e) => ShowPage(LibraryPage);
    private void ShowSettings_Click(object? sender, RoutedEventArgs e) => ShowPage(SettingsPage);

    private void ShowPage(Control page)
    {
        SearchPage.IsVisible = page == SearchPage;
        QueuePage.IsVisible = page == QueuePage;
        LibraryPage.IsVisible = page == LibraryPage;
        SettingsPage.IsVisible = page == SettingsPage;
        SetActive(SearchNav, page == SearchPage);
        SetActive(QueueNav, page == QueuePage);
        SetActive(LibraryNav, page == LibraryPage);
        SetActive(SettingsNav, page == SettingsPage);
    }

    private static void SetActive(Button button, bool active)
    {
        if (active && !button.Classes.Contains("active")) button.Classes.Add("active");
        else if (!active) button.Classes.Remove("active");
    }

    private void UpdateQueueCount() => QueueCount.Text = _jobs.Count(job => _jobTokens.ContainsKey(job.Id)).ToString();

    private static string PlatformLabel(string platform) => platform switch
    {
        "netease" => "网易云",
        "qq" => "QQ 音乐",
        "kugou" => "酷狗",
        _ => platform
    };

    private static string FormatBytes(long received, long? total)
    {
        static string Unit(double value) => value >= 1024 * 1024 ? $"{value / 1024 / 1024:0.0} MB" : $"{value / 1024:0} KB";
        return total is > 0 ? $"{Unit(received)} / {Unit(total.Value)}" : $"已接收 {Unit(received)}";
    }

    private static bool IsSupportedAudioPath(string path) =>
        new[] { ".mp3", ".flac", ".m4a", ".mp4", ".ogg", ".opus", ".wav", ".wma", ".aiff" }
            .Contains(Path.GetExtension(path), StringComparer.OrdinalIgnoreCase);

    private HashSet<MetadataField> SelectedMetadataFields()
    {
        var fields = new HashSet<MetadataField>();
        if (ApplyTitle.IsChecked == true) fields.Add(MetadataField.Title);
        if (ApplyArtist.IsChecked == true) fields.Add(MetadataField.Artist);
        if (ApplyAlbum.IsChecked == true) fields.Add(MetadataField.Album);
        if (ApplyAlbumArtist.IsChecked == true) fields.Add(MetadataField.AlbumArtist);
        if (ApplyGenre.IsChecked == true) fields.Add(MetadataField.Genre);
        if (ApplyYear.IsChecked == true) fields.Add(MetadataField.Year);
        if (ApplyTrackNumber.IsChecked == true) fields.Add(MetadataField.TrackNumber);
        if (ApplyLyrics.IsChecked == true) fields.Add(MetadataField.Lyrics);
        return fields;
    }

    private async void ShowError(string title, string message)
    {
        await Dispatcher.UIThread.InvokeAsync(() => SearchStatus.Text = $"{title}：{message}");
    }

    private void OnWindowClosed(object? sender, EventArgs e)
    {
        _searchCancellation?.Cancel();
        foreach (var token in _jobTokens.Values) token.Cancel();
        _providerCatalog.Dispose();
        _httpClient.Dispose();
    }

    private sealed record ModeChoice(string Name, MetadataSaveMode Value)
    {
        public override string ToString() => Name;
    }

    private sealed record LyricModeChoice(string Name, LyricSaveMode Value)
    {
        public override string ToString() => Name;
    }

    private sealed record ProviderStatusItem(string ProviderId, string Name, string Platforms, bool IsEnabled);
    private sealed record DownloadRequest(IMusicProvider Provider, Song Song, AudioQuality Quality);
}
