namespace MusicDesk.Core;

public sealed record AudioQuality(string Id, string Name, string? Bitrate = null);

public sealed record Song(
    string ProviderId,
    string Platform,
    string SourceName,
    string Id,
    string Title,
    string Artist,
    string Album,
    TimeSpan? Duration,
    Uri? CoverUri,
    IReadOnlyList<AudioQuality> Qualities)
{
    public string DurationText => Duration is null ? "—" : $"{(int)Duration.Value.TotalMinutes:00}:{Duration.Value.Seconds:00}";
}

public sealed record DownloadDescriptor(
    Uri Url,
    string FileName,
    string Format,
    Song Song,
    string? EmbeddedLyrics = null,
    Uri? CoverUri = null,
    IReadOnlyList<string>? LineLyrics = null);

public sealed record LyricCandidate(
    string SourceName,
    string Text,
    bool IsWordSynchronized,
    string? Language = null,
    double MatchScore = 0.0);

public sealed record TrackMetadata(
    string Title,
    string Artist,
    string Album,
    string AlbumArtist = "",
    string? Lyrics = null,
    byte[]? CoverImage = null,
    string? CoverMimeType = null,
    string? Year = null,
    string? Genre = null,
    int? TrackNumber = null,
    IReadOnlySet<MetadataField>? FieldsToWrite = null);

public enum MetadataField
{
    Title,
    Artist,
    Album,
    AlbumArtist,
    Lyrics,
    Genre,
    Year,
    TrackNumber,
    Cover
}

public interface ICredentialStore
{
    Task<string?> GetAsync(string providerId, CancellationToken cancellationToken = default);
    Task SetAsync(string providerId, string value, CancellationToken cancellationToken = default);
    Task DeleteAsync(string providerId, CancellationToken cancellationToken = default);
}

public interface IMusicProvider
{
    string Id { get; }
    string DisplayName { get; }
    IReadOnlyList<string> Platforms { get; }

    Task<IReadOnlyList<Song>> SearchAsync(string platform, string keyword, CancellationToken cancellationToken = default);
    Task<DownloadDescriptor> ResolveAsync(Song song, string qualityId, CancellationToken cancellationToken = default);
}

public interface ILyricsProvider
{
    string Id { get; }
    string DisplayName { get; }
    Task<IReadOnlyList<LyricCandidate>> SearchLyricsAsync(Song song, CancellationToken cancellationToken = default);
}

public interface IPluginFactory
{
    IReadOnlyList<IMusicProvider> CreateMusicProviders(PluginContext context);
    IReadOnlyList<ILyricsProvider> CreateLyricsProviders(PluginContext context);
}

public sealed record PluginManifest(string ApiVersion, string PluginId, string Version, string EntryAssembly);

public sealed record PluginContext(HttpClient HttpClient, ICredentialStore CredentialStore, string DataDirectory);

public sealed record DownloadProgress(long BytesReceived, long? TotalBytes)
{
    public double? Percentage => TotalBytes is > 0 ? Math.Clamp(BytesReceived * 100d / TotalBytes.Value, 0, 100) : null;
}

public enum LyricSaveMode
{
    Embedded,
    SidecarLrc
}

public enum MetadataSaveMode
{
    Embedded,
    SidecarJson
}

public sealed class AppSettings
{
    public string DownloadDirectory { get; set; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.MyMusic), "MusicDesk");
    public bool AutoTagDownloads { get; set; }
    public MetadataSaveMode MetadataSaveMode { get; set; } = MetadataSaveMode.Embedded;
    public LyricSaveMode LyricSaveMode { get; set; } = LyricSaveMode.Embedded;
    public List<string> EnabledProviders { get; set; } = ["chksz"];
    public bool SaveLyricsAlongsideDownloads { get; set; } = true;
}
