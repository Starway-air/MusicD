namespace MusicDesk.Core;

public static class LyricSelector
{
    public static LyricCandidate? Best(IEnumerable<LyricCandidate> candidates) => candidates
        .Where(candidate => !string.IsNullOrWhiteSpace(candidate.Text))
        .OrderByDescending(candidate => candidate.IsWordSynchronized)
        .ThenByDescending(candidate => candidate.MatchScore)
        .FirstOrDefault();
}
