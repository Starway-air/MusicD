# MusicDesk

Windows-first desktop music downloader and tag editor built with C#/.NET and Avalonia. The original website remains in `../music-downloader`; this app is a separate implementation.

## Run

Install the .NET 10 SDK, then from this directory run:

```powershell
dotnet restore MusicDesk.sln
dotnet run --project src/MusicDesk.App
```

The default provider is ChKSz. Add a personal API Key in **设置与来源**. The key is stored in Windows Credential Manager; it is not written to `settings.json` or logged by the application. Downloads default to `Music\MusicDesk` and can be changed in settings.

## Features

- Search Netease Cloud Music, QQ Music and Kugou in parallel, then choose a source and its native quality.
- Queue up to three active downloads with progress, cancellation and retry.
- Optionally write metadata and matched lyrics after download. Metadata and lyrics can be embedded independently or saved as sidecars.
- Import local audio files or folders, select multiple tracks, and apply checked metadata fields without replacing unchecked fields.
- Extend music and lyric sources through versioned .NET provider plugins.

## Build

```powershell
dotnet test MusicDesk.sln
dotnet publish src/MusicDesk.App -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true
```

The published executable is under `src/MusicDesk.App/bin/Release/net10.0/win-x64/publish/`.
Run `./publish.ps1` to publish the self-contained app and build both installers. Use `bootstrapper/bin/x64/Release/MusicDesk-Installer.exe` for the Windows setup wizard, or `installer/bin/x64/Release/en-us/MusicDesk-Setup.msi` for direct MSI deployment. Both install per-user under `%LOCALAPPDATA%\MusicDesk`, add Start menu and desktop shortcuts, and support normal Windows uninstall. Settings, credentials and plugins are stored separately and remain available after uninstall.

## Plugin installation

Create one folder under `%APPDATA%\MusicDesk\plugins\<plugin-id>`, copy the plugin assembly and its dependencies there, and add a `musicdesk.plugin.json` manifest. Open **设置与来源 → 打开插件目录**, install only plugins you trust, and restart MusicDesk to load them. The application lists each provider and lets you enable or disable it.

Plugin authors can use the public contracts in `src/MusicDesk.Core`. A factory implements `IPluginFactory` and returns one or more `IMusicProvider` and optional `ILyricsProvider` implementations.

Manifest example:

```json
{
  "apiVersion": "1.0",
  "pluginId": "example-source",
  "version": "1.0.0",
  "entryAssembly": "ExampleSource.dll"
}
```

Provider credentials are stored by provider ID in Windows Credential Manager. Do not put API keys in plugin manifests, source files, or exception messages.
