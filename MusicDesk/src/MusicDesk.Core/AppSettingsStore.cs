using System.Text.Json;

namespace MusicDesk.Core;

public sealed class AppSettingsStore
{
    private static readonly JsonSerializerOptions JsonOptions = new() { WriteIndented = true };

    public string AppDataDirectory { get; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "MusicDesk");
    public string PluginDirectory => Path.Combine(AppDataDirectory, "plugins");
    private string SettingsPath => Path.Combine(AppDataDirectory, "settings.json");

    public async Task<AppSettings> LoadAsync(CancellationToken cancellationToken = default)
    {
        try
        {
            if (File.Exists(SettingsPath))
            {
                await using var input = File.OpenRead(SettingsPath);
                return await JsonSerializer.DeserializeAsync<AppSettings>(input, JsonOptions, cancellationToken) ?? new AppSettings();
            }
        }
        catch (JsonException) { }
        catch (IOException) { }
        return new AppSettings();
    }

    public async Task SaveAsync(AppSettings settings, CancellationToken cancellationToken = default)
    {
        Directory.CreateDirectory(AppDataDirectory);
        var temporary = SettingsPath + ".tmp";
        await using (var output = new FileStream(temporary, FileMode.Create, FileAccess.Write, FileShare.None, 4096, true))
            await JsonSerializer.SerializeAsync(output, settings, JsonOptions, cancellationToken);
        File.Move(temporary, SettingsPath, overwrite: true);
    }
}
