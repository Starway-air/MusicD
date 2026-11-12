namespace MusicDesk.Core;

public sealed record ProviderSearchFailure(string ProviderName, string Platform, string Message);
public sealed record SearchResponse(IReadOnlyList<Song> Songs, IReadOnlyList<ProviderSearchFailure> Failures);

public sealed class SearchService(ProviderCatalog catalog)
{
    public async Task<SearchResponse> SearchAsync(
        IEnumerable<string> providerIds,
        IEnumerable<string> platforms,
        string keyword,
        CancellationToken cancellationToken = default)
    {
        var enabledIds = providerIds.ToHashSet(StringComparer.OrdinalIgnoreCase);
        var selectedPlatforms = platforms.ToHashSet(StringComparer.OrdinalIgnoreCase);
        var requests = catalog.Providers
            .Where(provider => enabledIds.Contains(provider.Id))
            .SelectMany(provider => provider.Platforms
                .Where(selectedPlatforms.Contains)
                .Select(platform => (Provider: provider, Platform: platform)));

        var errors = new List<ProviderSearchFailure>();
        var batches = await Task.WhenAll(requests.Select(async request =>
        {
            try
            {
                return await request.Provider.SearchAsync(request.Platform, keyword, cancellationToken);
            }
            catch (OperationCanceledException) when (cancellationToken.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception exception)
            {
                lock (errors)
                    errors.Add(new ProviderSearchFailure(request.Provider.DisplayName, request.Platform, exception.Message));
                return Array.Empty<Song>();
            }
        }));

        var songs = batches.SelectMany(batch => batch)
            .GroupBy(song => $"{song.ProviderId}:{song.Platform}:{song.Id}", StringComparer.OrdinalIgnoreCase)
            .Select(group => group.First())
            .ToArray();
        return new SearchResponse(songs, errors);
    }
}
