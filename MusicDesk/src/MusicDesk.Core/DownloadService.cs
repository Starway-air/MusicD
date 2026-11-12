using System.Net.Http.Headers;

namespace MusicDesk.Core;

public sealed class DownloadService(HttpClient httpClient)
{
    public async Task<string> DownloadAsync(
        DownloadDescriptor descriptor,
        string outputDirectory,
        IProgress<DownloadProgress>? progress = null,
        CancellationToken cancellationToken = default)
    {
        if (descriptor.Url.Scheme is not ("http" or "https"))
            throw new InvalidOperationException("下载地址必须使用 HTTP 或 HTTPS。");

        Directory.CreateDirectory(outputDirectory);
        var safeName = SanitizeFileName(descriptor.FileName);
        if (Path.GetExtension(safeName).Length == 0)
            safeName += "." + SanitizeExtension(descriptor.Format);

        var (destination, temporary, output) = ReserveDestination(outputDirectory, safeName);
        try
        {
            await using (output)
            {
            using var request = new HttpRequestMessage(HttpMethod.Get, descriptor.Url);
            request.Headers.UserAgent.Add(new ProductInfoHeaderValue("MusicDesk", "1.0"));
            using var response = await httpClient.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, cancellationToken);
            response.EnsureSuccessStatusCode();

            var total = response.Content.Headers.ContentLength;
            if (total == 0)
                throw new InvalidDataException("下载源返回了空文件。");

            await using var input = await response.Content.ReadAsStreamAsync(cancellationToken);
            var buffer = new byte[128 * 1024];
            long received = 0;
            int count;
            while ((count = await input.ReadAsync(buffer, cancellationToken)) > 0)
            {
                await output.WriteAsync(buffer.AsMemory(0, count), cancellationToken);
                received += count;
                progress?.Report(new DownloadProgress(received, total));
            }

            if (received == 0)
                throw new InvalidDataException("下载源返回了空文件。");

            await output.FlushAsync(cancellationToken);
            }
            File.Move(temporary, destination);
            return destination;
        }
        catch
        {
            if (File.Exists(temporary)) File.Delete(temporary);
            throw;
        }
    }

    public static string CreateFileName(Song song, string format) =>
        $"{SanitizeFileNamePart(song.Title)}-{SanitizeFileNamePart(song.Artist)}.{SanitizeExtension(format)}";

    private static (string Destination, string Temporary, FileStream Output) ReserveDestination(string directory, string fileName)
    {
        var stem = Path.GetFileNameWithoutExtension(fileName);
        var extension = Path.GetExtension(fileName);
        for (var suffix = 1; ; suffix++)
        {
            var candidateName = suffix == 1 ? fileName : $"{stem} ({suffix}){extension}";
            var candidate = Path.Combine(directory, candidateName);
            var temporary = candidate + ".part";
            if (File.Exists(candidate)) continue;
            try
            {
                var output = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None, 128 * 1024, true);
                return (candidate, temporary, output);
            }
            catch (IOException) when (File.Exists(temporary)) { }
        }
    }

    private static string SanitizeFileName(string value)
    {
        var extension = Path.GetExtension(value);
        var name = Path.GetFileNameWithoutExtension(value);
        return SanitizeFileNamePart(name) + extension;
    }

    private static string SanitizeFileNamePart(string value)
    {
        var invalid = Path.GetInvalidFileNameChars().Concat("<>:\"/\\|?*".ToCharArray()).ToHashSet();
        var cleaned = new string(value.Select(character => invalid.Contains(character) || char.IsControl(character) ? '_' : character).ToArray());
        cleaned = string.Join(' ', cleaned.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries)).Trim().TrimEnd('.');
        return string.IsNullOrWhiteSpace(cleaned) ? "未知歌曲" : cleaned;
    }

    private static string SanitizeExtension(string value)
    {
        var extension = new string(value.ToLowerInvariant().Where(char.IsAsciiLetterOrDigit).Take(10).ToArray());
        return extension.Length == 0 ? "mp3" : extension;
    }
}
