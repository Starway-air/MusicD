using ATL;

namespace MusicDesk.Core;

public sealed record AudioTagSnapshot(
    string Path,
    string Title,
    string Artist,
    string Album,
    string AlbumArtist,
    string Lyrics,
    string Genre,
    string Year,
    int TrackNumber,
    long DurationMs,
    string Format,
    bool CanWrite);

public sealed class AudioTagService
{
    public IReadOnlyList<AudioTagSnapshot> ReadFiles(IEnumerable<string> paths)
    {
        var items = new List<AudioTagSnapshot>();
        foreach (var path in paths)
        {
            try { items.Add(ReadFile(path)); }
            catch (Exception exception) when (exception is IOException or ArgumentException or InvalidOperationException)
            {
                items.Add(new AudioTagSnapshot(path, Path.GetFileNameWithoutExtension(path), "", "", "", "", "", "", 0, 0,
                    Path.GetExtension(path).TrimStart('.').ToUpperInvariant(), false));
            }
        }
        return items;
    }

    public AudioTagSnapshot ReadFile(string path)
    {
        var track = new Track(path);
        var lyrics = track.Lyrics.FirstOrDefault();
        return new AudioTagSnapshot(path, track.Title, track.Artist, track.Album, track.AlbumArtist,
            lyrics?.UnsynchronizedLyrics ?? lyrics?.FormatSynch() ?? "", track.Genre, track.Year?.ToString() ?? "", track.TrackNumber ?? 0, checked((long)track.DurationMs),
            Path.GetExtension(path).TrimStart('.').ToUpperInvariant(), true);
    }

    public void WriteFile(string path, TrackMetadata metadata)
    {
        var track = new Track(path);
        var selected = metadata.FieldsToWrite;
        bool ShouldWrite(MetadataField field, string? value) => selected?.Contains(field) ?? !string.IsNullOrWhiteSpace(value);

        if (ShouldWrite(MetadataField.Title, metadata.Title)) track.Title = metadata.Title;
        if (ShouldWrite(MetadataField.Artist, metadata.Artist)) track.Artist = metadata.Artist;
        if (ShouldWrite(MetadataField.Album, metadata.Album)) track.Album = metadata.Album;
        if (ShouldWrite(MetadataField.AlbumArtist, metadata.AlbumArtist)) track.AlbumArtist = metadata.AlbumArtist;
        if (ShouldWrite(MetadataField.Lyrics, metadata.Lyrics))
        {
            track.Lyrics.Clear();
            if (!string.IsNullOrWhiteSpace(metadata.Lyrics))
            {
                var lyric = new LyricsInfo();
                lyric.Parse(metadata.Lyrics);
                track.Lyrics.Add(lyric);
            }
        }
        if (ShouldWrite(MetadataField.Genre, metadata.Genre)) track.Genre = metadata.Genre;
        if (selected?.Contains(MetadataField.Year) == true)
            track.Year = int.TryParse(metadata.Year, out var selectedYear) ? selectedYear : null;
        else if (int.TryParse(metadata.Year, out var year)) track.Year = year;
        if (selected?.Contains(MetadataField.TrackNumber) == true)
            track.TrackNumber = metadata.TrackNumber;
        else if (metadata.TrackNumber is > 0)
            track.TrackNumber = metadata.TrackNumber.Value;
        if (metadata.CoverImage is { Length: > 0 } && (selected?.Contains(MetadataField.Cover) ?? true))
        {
            var picture = PictureInfo.fromBinaryData(metadata.CoverImage, PictureInfo.PIC_TYPE.Front);
            picture.Description = "Cover";
            track.EmbeddedPictures.Clear();
            track.EmbeddedPictures.Add(picture);
        }
        track.Save();
    }
}
