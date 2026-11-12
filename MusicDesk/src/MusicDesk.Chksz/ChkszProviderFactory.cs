using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using MusicDesk.Core;

namespace MusicDesk.Chksz;

public sealed class ChkszProviderFactory : IPluginFactory
{
    public IReadOnlyList<IMusicProvider> CreateMusicProviders(PluginContext context) => [new ChkszProvider(context)];
    public IReadOnlyList<ILyricsProvider> CreateLyricsProviders(PluginContext context) => [new ChkszProvider(context)];
}

public sealed class ChkszProvider(PluginContext context) : IMusicProvider, ILyricsProvider
{
    private static readonly Regex ApiKeyPattern = new("^chksz_[A-Za-z0-9._~-]+$", RegexOptions.Compiled | RegexOptions.CultureInvariant);
    private static readonly IReadOnlyList<AudioQuality> NeteaseQualities =
    [
        new("standard", "标准", "128 kbps"),
        new("exhigh", "极高", "320 kbps"),
        new("lossless", "无损", "FLAC"),
        new("hires", "Hi-Res"),
        new("jyeffect", "鲸云音效"),
        new("sky", "沉浸环绕"),
        new("jymaster", "母带")
    ];

    private static readonly IReadOnlyList<AudioQuality> SharedQualities =
    [
        new("128k", "128 kbps"),
        new("320k", "320 kbps"),
        new("flac", "FLAC"),
        new("hires", "Hi-Res"),
        new("master", "母带")
    ];

    public string Id => "chksz";
    public string DisplayName => "ChKSz";
    public IReadOnlyList<string> Platforms => ["netease", "qq", "kugou"];

    public async Task<IReadOnlyList<Song>> SearchAsync(
        string platform,
        string keyword,
        CancellationToken cancellationToken = default)
    {
        var (path, parameters) = platform switch
        {
            "netease" => ("/api/163_search", new Dictionary<string, string> { ["keyword"] = keyword, ["limit"] = "30", ["offset"] = "0" }),
            "qq" => ("/api/qq_music", new Dictionary<string, string> { ["msg"] = keyword, ["num"] = "30" }),
            "kugou" => ("/api/kugou_music", new Dictionary<string, string> { ["msg"] = keyword }),
            _ => throw new ArgumentException("不支持的音乐来源。", nameof(platform))
        };

        if (string.IsNullOrWhiteSpace(keyword) || keyword.Trim().Length > 100)
            throw new ArgumentException("请输入 1 至 100 个字符的歌名或歌手。");

        var root = await RequestJsonAsync(path, parameters, cancellationToken);
        var sourceName = platform switch { "netease" => "网易云音乐", "qq" => "QQ 音乐", _ => "酷狗音乐" };
        return EnumerateSongNodes(root)
            .Select((node, index) => MapSong(platform, sourceName, node, index))
            .Where(song => !string.IsNullOrWhiteSpace(song.Id) && !string.IsNullOrWhiteSpace(song.Title))
            .ToArray();
    }

    public async Task<DownloadDescriptor> ResolveAsync(
        Song song,
        string qualityId,
        CancellationToken cancellationToken = default)
    {
        var (path, parameters) = song.Platform switch
        {
            "netease" => ("/api/163_music", new Dictionary<string, string>
            {
                ["id"] = song.Id, ["level"] = qualityId, ["type"] = "json"
            }),
            "qq" => ("/api/qq_music", new Dictionary<string, string>
            {
                ["mid"] = song.Id, ["size"] = qualityId
            }),
            "kugou" => ("/api/kugou_music", new Dictionary<string, string>
            {
                ["id"] = song.Id, ["size"] = qualityId
            }),
            _ => throw new InvalidOperationException("歌曲来源不受支持。")
        };

        var data = await RequestJsonAsync(path, parameters, cancellationToken);
        var urlText = FindString(data, "url", "play_url", "download_url");
        if (!Uri.TryCreate(urlText, UriKind.Absolute, out var url) || url.Scheme is not ("http" or "https"))
            throw new InvalidOperationException("该歌曲暂不提供所选音质。");

        var title = FindString(data, "name", "songname", "title") ?? song.Title;
        var artist = FindString(data, "singer", "artist", "artists") ?? song.Artist;
        var album = FindString(data, "album", "albumname") ?? song.Album;
        var format = FindString(data, "format", "type") ?? Path.GetExtension(url.AbsolutePath).TrimStart('.');
        if (string.IsNullOrWhiteSpace(format)) format = "mp3";
        var coverText = FindString(data, "cover", "pic", "picUrl");
        Uri? cover = Uri.TryCreate(coverText, UriKind.Absolute, out var coverUri) ? coverUri : song.CoverUri;
        var enriched = song with { Title = title, Artist = artist, Album = album, CoverUri = cover };
        var lyrics = FindString(data, "lrc", "lyric", "lyrics");
        return new DownloadDescriptor(url, DownloadService.CreateFileName(enriched, format), format, enriched, lyrics, cover);
    }

    public async Task<IReadOnlyList<LyricCandidate>> SearchLyricsAsync(Song song, CancellationToken cancellationToken = default)
    {
        if (song.Platform != "netease") return [];
        var root = await RequestJsonAsync("/api/163_lyric", new Dictionary<string, string> { ["id"] = song.Id }, cancellationToken);
        var wordLyric = FindString(root, "yrc", "yrcContent", "wordLyric");
        var lineLyric = FindString(root, "lrc", "lyric", "lyrics");
        var translated = FindString(root, "tlyric", "translatedLyric");
        var candidates = new List<LyricCandidate>();
        if (!string.IsNullOrWhiteSpace(wordLyric)) candidates.Add(new LyricCandidate(DisplayName, wordLyric, true, MatchScore: 1));
        if (!string.IsNullOrWhiteSpace(lineLyric)) candidates.Add(new LyricCandidate(DisplayName, lineLyric, false, MatchScore: 1));
        if (!string.IsNullOrWhiteSpace(translated)) candidates.Add(new LyricCandidate(DisplayName + " 翻译", translated, false, "zh", 0.9));
        return candidates;
    }

    public IReadOnlyList<AudioQuality> GetQualities(string platform) => platform == "netease" ? NeteaseQualities : SharedQualities;

    private async Task<JsonNode> RequestJsonAsync(
        string path,
        IReadOnlyDictionary<string, string> parameters,
        CancellationToken cancellationToken)
    {
        var key = await context.CredentialStore.GetAsync(Id, cancellationToken);
        if (string.IsNullOrWhiteSpace(key) || !ApiKeyPattern.IsMatch(key))
            throw new InvalidOperationException("请先在设置中填写有效的 ChKSz API Key。");

        var query = string.Join("&", parameters.Select(pair =>
            $"{Uri.EscapeDataString(pair.Key)}={Uri.EscapeDataString(pair.Value)}"));
        query += $"&apikey={Uri.EscapeDataString(key)}";
        var uri = new Uri($"https://api.chksz.com{path}?{query}");

        for (var attempt = 0; ; attempt++)
        {
            HttpResponseMessage response;
            try { response = await context.HttpClient.GetAsync(uri, cancellationToken); }
            catch (HttpRequestException exception)
            {
                var safeMessage = exception.Message.Replace(key, "[已隐藏]", StringComparison.Ordinal);
                throw new HttpRequestException(safeMessage, exception, exception.StatusCode);
            }
            using (response)
            {
            if (response.StatusCode == System.Net.HttpStatusCode.TooManyRequests && attempt == 0)
            {
                var retryAfter = response.Headers.RetryAfter?.Delta
                    ?? (response.Headers.RetryAfter?.Date is { } retryDate ? retryDate - DateTimeOffset.UtcNow : TimeSpan.FromSeconds(1));
                await Task.Delay(retryAfter > TimeSpan.Zero ? retryAfter : TimeSpan.FromSeconds(1), cancellationToken);
                continue;
            }

            var content = await response.Content.ReadAsStringAsync(cancellationToken);
            JsonNode? root;
            try { root = JsonNode.Parse(content); }
            catch (JsonException) { throw new InvalidOperationException("音乐接口返回了无法识别的响应。"); }

            if (!response.IsSuccessStatusCode)
            {
                var status = (int)response.StatusCode;
                var message = FindString(root, "msg", "message") ?? "音乐接口请求失败。";
                message = message.Replace(key, "[已隐藏]", StringComparison.Ordinal);
                if (status == 401) message = "API Key 无效，请检查设置。";
                if (status == 402) message = "API 额度已用完。";
                if (status == 429) message = "请求过于频繁，请稍后再试。";
                if (status == 503) message = "音乐服务暂不可用，请稍后重试。";
                throw new HttpRequestException(message, null, response.StatusCode);
            }

            return root ?? new JsonObject();
            }
        }
    }

    private static Song MapSong(string platform, string sourceName, JsonNode node, int index)
    {
        var id = FindString(node, "id", "mid", "songid", "songmid") ?? "";
        var title = FindString(node, "name", "songname", "title") ?? "未知歌曲";
        var artist = FindString(node, "singer", "artist", "artists") ?? "未知歌手";
        var album = FindString(node, "album", "albumname") ?? "";
        var coverText = FindString(node, "cover", "pic", "picUrl");
        Uri? cover = Uri.TryCreate(coverText, UriKind.Absolute, out var coverUri) ? coverUri : null;
        var seconds = ReadDurationSeconds(FindNode(node, "duration", "interval", "dt"));
        return new Song("chksz", platform, sourceName, id, title, artist, album,
            seconds is > 0 ? TimeSpan.FromSeconds(seconds.Value) : null,
            cover, platform == "netease" ? NeteaseQualities : SharedQualities);
    }

    private static IEnumerable<JsonNode> EnumerateSongNodes(JsonNode node)
    {
        var array = FindArray(node, "list", "songs", "result", "data");
        if (array is null) return [];
        return array.Where(item => item is JsonObject).Select(item => item!);
    }

    private static JsonArray? FindArray(JsonNode node, params string[] names)
    {
        if (node is JsonArray array) return array;
        if (node is not JsonObject obj) return null;
        foreach (var name in names)
        {
            if (obj[name] is JsonArray value) return value;
            if (obj[name] is JsonObject nested && FindArray(nested, names) is { } result) return result;
        }
        foreach (var property in obj.Select(pair => pair.Value).OfType<JsonObject>())
            if (FindArray(property, names) is { } result) return result;
        return null;
    }

    private static JsonNode? FindNode(JsonNode? node, params string[] names)
    {
        if (node is not JsonObject obj) return null;
        foreach (var name in names)
            if (obj.TryGetPropertyValue(name, out var value) && value is not null) return value;
        foreach (var child in obj.Select(pair => pair.Value))
            if (FindNode(child, names) is { } result) return result;
        return null;
    }

    private static string? FindString(JsonNode? node, params string[] names)
    {
        var value = FindNode(node, names);
        if (value is JsonValue jsonValue)
        {
            if (jsonValue.TryGetValue<string>(out var text)) return text;
            if (jsonValue.TryGetValue<int>(out var number)) return number.ToString(CultureInfo.InvariantCulture);
            if (jsonValue.TryGetValue<long>(out var longNumber)) return longNumber.ToString(CultureInfo.InvariantCulture);
        }
        return null;
    }

    private static double? ReadDurationSeconds(JsonNode? node)
    {
        if (node is not JsonValue value) return null;
        if (value.TryGetValue<double>(out var milliseconds))
            return milliseconds > 10000 ? milliseconds / 1000 : milliseconds;
        if (!value.TryGetValue<string>(out var text) || string.IsNullOrWhiteSpace(text)) return null;
        var parts = text.Split(':');
        if (parts.Length == 2
            && int.TryParse(parts[0], NumberStyles.Integer, CultureInfo.InvariantCulture, out var minutes)
            && double.TryParse(parts[1], NumberStyles.Float, CultureInfo.InvariantCulture, out var remainingSeconds))
            return minutes * 60 + remainingSeconds;
        if (TimeSpan.TryParse(text, CultureInfo.InvariantCulture, out var duration)) return duration.TotalSeconds;
        return double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out var seconds) ? seconds : null;
    }
}
