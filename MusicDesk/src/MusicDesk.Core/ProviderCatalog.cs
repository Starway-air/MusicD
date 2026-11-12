using System.Reflection;
using System.Runtime.Loader;
using System.Text.Json;

namespace MusicDesk.Core;

public sealed class ProviderCatalog : IDisposable
{
    private readonly List<AssemblyLoadContext> _loadContexts = [];
    private readonly List<IMusicProvider> _providers = [];
    private readonly List<ILyricsProvider> _lyricsProviders = [];

    public IReadOnlyList<IMusicProvider> Providers => _providers;
    public IReadOnlyList<ILyricsProvider> LyricsProviders => _lyricsProviders;

    public void AddFactory(IPluginFactory factory, PluginContext context)
    {
        _providers.AddRange(factory.CreateMusicProviders(context));
        _lyricsProviders.AddRange(factory.CreateLyricsProviders(context));
    }

    public IReadOnlyList<string> LoadPlugins(string pluginDirectory, PluginContext context)
    {
        if (!Directory.Exists(pluginDirectory)) return [];

        var errors = new List<string>();
        foreach (var manifestPath in Directory.EnumerateFiles(pluginDirectory, "musicdesk.plugin.json", SearchOption.AllDirectories))
        {
            try
            {
                var manifest = JsonSerializer.Deserialize<PluginManifest>(File.ReadAllText(manifestPath))
                    ?? throw new InvalidDataException("插件清单为空。");
                if (manifest.ApiVersion != "1.0")
                    throw new InvalidDataException($"不支持插件 API 版本 {manifest.ApiVersion}。");
                if (string.IsNullOrWhiteSpace(manifest.PluginId) || string.IsNullOrWhiteSpace(manifest.Version))
                    throw new InvalidDataException("插件清单缺少 ID 或版本号。");

                var pluginRoot = Path.GetDirectoryName(Path.GetFullPath(manifestPath))!;
                var entryPath = Path.GetFullPath(Path.Combine(pluginRoot, manifest.EntryAssembly));
                if (!entryPath.StartsWith(pluginRoot + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase) || !File.Exists(entryPath))
                    throw new InvalidDataException("插件入口程序集不存在或路径无效。");

                var loadContext = new PluginLoadContext(entryPath);
                var assembly = loadContext.LoadFromAssemblyPath(entryPath);
                var factories = assembly.GetTypes()
                    .Where(type => !type.IsAbstract && !type.IsInterface && typeof(IPluginFactory).IsAssignableFrom(type))
                    .Select(type => (IPluginFactory?)Activator.CreateInstance(type))
                    .Where(factory => factory is not null);

                var foundFactory = false;
                foreach (var factory in factories)
                {
                    AddFactory(factory!, context);
                    foundFactory = true;
                }
                if (!foundFactory) throw new InvalidDataException("插件中没有 IPluginFactory 实现。");

                _loadContexts.Add(loadContext);
            }
            catch (Exception exception)
            {
                errors.Add($"{Path.GetFileName(Path.GetDirectoryName(manifestPath))}: {exception.GetBaseException().Message}");
            }
        }

        return errors;
    }

    public void Dispose()
    {
        foreach (var context in _loadContexts)
            context.Unload();
    }

    private sealed class PluginLoadContext(string pluginPath) : AssemblyLoadContext(isCollectible: true)
    {
        private readonly AssemblyDependencyResolver _resolver = new(pluginPath);

        protected override Assembly? Load(AssemblyName assemblyName)
        {
            if (assemblyName.Name == typeof(IPluginFactory).Assembly.GetName().Name)
                return typeof(IPluginFactory).Assembly;

            var path = _resolver.ResolveAssemblyToPath(assemblyName);
            return path is null ? null : LoadFromAssemblyPath(path);
        }

        protected override IntPtr LoadUnmanagedDll(string unmanagedDllName)
        {
            var path = _resolver.ResolveUnmanagedDllToPath(unmanagedDllName);
            return path is null ? IntPtr.Zero : LoadUnmanagedDllFromPath(path);
        }
    }
}
