using System.Net;
using System.Text;
using MusicDesk.Chksz;
using MusicDesk.Core;
using Xunit;

namespace MusicDesk.Core.Tests;

public sealed class CoreBehaviorTests
{
    [Fact]
    public void FileNameUsesTitleArtistAndSafeExtension()
    {
        var song = SongFixture("A/B:C?", "Singer*Name", "netease", "1");

        Assert.Equal("A_B_C_-Singer_Name.flac", DownloadService.CreateFileName(song, ".FLAC!"));
    }

    [Fact]
    public void LyricSelectorPrefersWordSynchronizedLyricsBeforeScore()
    {
        var line = new LyricCandidate("line", "line lyrics", false, MatchScore: 1.0);
        var word = new LyricCandidate("word", "word lyrics", true, MatchScore: 0.6);

        Assert.Same(word, LyricSelector.Best([line, word]));
    }

    [Fact]
    public async Task DownloadCreatesUniqueCompleteFilesAndReportsProgress()
    {
        var bytes = Encoding.UTF8.GetBytes("audio-data");
        using var client = new HttpClient(new StaticHandler(bytes));
        var service = new DownloadService(client);
        var directory = Path.Combine(Path.GetTempPath(), "MusicDesk.Tests", Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            var song = SongFixture("Title", "Artist", "netease", "1");
            var descriptor = new DownloadDescriptor(new Uri("https://cdn.example.test/music.mp3"), "Title-Artist.mp3", "mp3", song);
            var progress = new InlineProgress<DownloadProgress>();

            var first = await service.DownloadAsync(descriptor, directory, progress);
            var second = await service.DownloadAsync(descriptor, directory);

            Assert.Equal("Title-Artist.mp3", Path.GetFileName(first));
            Assert.Equal("Title-Artist (2).mp3", Path.GetFileName(second));
            Assert.Equal(bytes, await File.ReadAllBytesAsync(first));
            Assert.Equal(bytes.Length, progress.Values.Last().BytesReceived);
        }
        finally
        {
            Directory.Delete(directory, recursive: true);
        }
    }

    [Fact]
    public void AudioTagWritesOnlySelectedFieldsAndPreservesTheRest()
    {
        var path = Path.Combine(Path.GetTempPath(), $"musicdesk-{Guid.NewGuid():N}.wav");
        try
        {
            CreateWaveFile(path);
            var tags = new AudioTagService();
            tags.WriteFile(path, new TrackMetadata("Original", "Keep Artist", "Keep Album"));
            tags.WriteFile(path, new TrackMetadata("Updated", "", "", FieldsToWrite: new HashSet<MetadataField> { MetadataField.Title }));

            var saved = tags.ReadFile(path);
            Assert.Equal("Updated", saved.Title);
            Assert.Equal("Keep Artist", saved.Artist);
            Assert.Equal("Keep Album", saved.Album);

            tags.WriteFile(path, new TrackMetadata("", "", "", FieldsToWrite: new HashSet<MetadataField> { MetadataField.Artist }));
            Assert.Equal("", tags.ReadFile(path).Artist);
        }
        finally
        {
            if (File.Exists(path)) File.Delete(path);
        }
    }

    [Fact]
    public async Task SearchAggregatesSelectedPlatformsAndCapturesProviderFailures()
    {
        using var catalog = new ProviderCatalog();
        catalog.AddFactory(new FakeProviderFactory(), new PluginContext(new HttpClient(), new FakeCredentials(), ""));
        var service = new SearchService(catalog);

        var response = await service.SearchAsync(["fake"], ["netease", "qq", "kugou"], "track");

        Assert.Equal(2, response.Songs.Count);
        Assert.Single(response.Failures);
        Assert.Equal("kugou", response.Failures[0].Platform);
    }

    [Fact]
    public async Task ChkszProviderMapsSearchAndResolvesSelectedQualityWithoutCallingNetwork()
    {
        var handler = new RecordingHandler(request => request.RequestUri!.AbsolutePath switch
        {
            "/api/qq_music" when request.RequestUri.Query.Contains("num=30") =>
                "{\"code\":200,\"list\":[{\"mid\":\"mid-42\",\"name\":\"Song\",\"singer\":\"Artist\",\"album\":\"Album\",\"interval\":\"03:21\"}]}",
            "/api/qq_music" =>
                "{\"url\":\"https://cdn.example.test/song.flac\",\"name\":\"Song\",\"singer\":\"Artist\",\"album\":\"Album\",\"format\":\"flac\"}",
            _ => throw new InvalidOperationException("Unexpected API path.")
        });
        using var client = new HttpClient(handler);
        var context = new PluginContext(client, new FakeCredentials("chksz_test-only"), "");
        var provider = new ChkszProvider(context);

        var songs = await provider.SearchAsync("qq", "song");
        var song = Assert.Single(songs);
        var descriptor = await provider.ResolveAsync(song, "flac");

        Assert.Equal("chksz", song.ProviderId);
        Assert.Equal("qq", song.Platform);
        Assert.Equal("mid-42", song.Id);
        Assert.Equal(TimeSpan.FromMinutes(3) + TimeSpan.FromSeconds(21), song.Duration);
        Assert.Equal("flac", handler.Requests[1].Query["size"]);
        Assert.Equal("chksz_test-only", handler.Requests[0].Query["apikey"]);
        Assert.Equal("Song-Artist.flac", descriptor.FileName);
    }

    private static Song SongFixture(string title, string artist, string platform, string id) =>
        new("fake", platform, "Test source", id, title, artist, "Album", null, null, []);

    private sealed class FakeCredentials(string? key = null) : ICredentialStore
    {
        public Task<string?> GetAsync(string providerId, CancellationToken cancellationToken = default) => Task.FromResult(key);
        public Task SetAsync(string providerId, string value, CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task DeleteAsync(string providerId, CancellationToken cancellationToken = default) => Task.CompletedTask;
    }

    private sealed class FakeProviderFactory : IPluginFactory
    {
        public IReadOnlyList<IMusicProvider> CreateMusicProviders(PluginContext context) => [new FakeProvider()];
        public IReadOnlyList<ILyricsProvider> CreateLyricsProviders(PluginContext context) => [];
    }

    private sealed class FakeProvider : IMusicProvider
    {
        public string Id => "fake";
        public string DisplayName => "Fake";
        public IReadOnlyList<string> Platforms => ["netease", "qq", "kugou"];

        public Task<IReadOnlyList<Song>> SearchAsync(string platform, string keyword, CancellationToken cancellationToken = default)
        {
            if (platform == "kugou") throw new InvalidOperationException("offline");
            return Task.FromResult<IReadOnlyList<Song>>([SongFixture(keyword, "Artist", platform, platform)]);
        }

        public Task<DownloadDescriptor> ResolveAsync(Song song, string qualityId, CancellationToken cancellationToken = default) =>
            throw new NotSupportedException();
    }

    private sealed class RecordingHandler(Func<HttpRequestMessage, string> responseFactory) : HttpMessageHandler
    {
        public List<(string Path, Dictionary<string, string> Query)> Requests { get; } = [];

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            var uri = request.RequestUri!;
            var query = uri.Query.TrimStart('?').Split('&', StringSplitOptions.RemoveEmptyEntries)
                .Select(part => part.Split('=', 2))
                .ToDictionary(pair => Uri.UnescapeDataString(pair[0]), pair => Uri.UnescapeDataString(pair.ElementAtOrDefault(1) ?? ""));
            Requests.Add((uri.AbsolutePath, query));
            var content = responseFactory(request);
            return Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(content, Encoding.UTF8, "application/json")
            });
        }
    }

    private sealed class StaticHandler(byte[] content) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(content) });
    }

    private sealed class InlineProgress<T> : IProgress<T>
    {
        public List<T> Values { get; } = [];
        public void Report(T value) => Values.Add(value);
    }

    private static void CreateWaveFile(string path)
    {
        const int sampleRate = 8000;
        const short channels = 1;
        const short bitsPerSample = 16;
        const int dataLength = sampleRate * channels * (bitsPerSample / 8);
        using var stream = File.Create(path);
        using var writer = new BinaryWriter(stream, Encoding.ASCII, leaveOpen: false);
        writer.Write(Encoding.ASCII.GetBytes("RIFF"));
        writer.Write(36 + dataLength);
        writer.Write(Encoding.ASCII.GetBytes("WAVE"));
        writer.Write(Encoding.ASCII.GetBytes("fmt "));
        writer.Write(16);
        writer.Write((short)1);
        writer.Write(channels);
        writer.Write(sampleRate);
        writer.Write(sampleRate * channels * (bitsPerSample / 8));
        writer.Write((short)(channels * (bitsPerSample / 8)));
        writer.Write(bitsPerSample);
        writer.Write(Encoding.ASCII.GetBytes("data"));
        writer.Write(dataLength);
        writer.Write(new byte[dataLength]);
    }
}
