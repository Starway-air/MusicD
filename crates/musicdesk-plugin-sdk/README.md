# MusicDesk Plugin SDK

`musicdesk-plugin-sdk` defines ABI version 1, the source-plugin data model, request dispatch, and two transports. The SDK depends only on `serde` and `serde_json`. Set your plugin package version, edition, and license from the MusicDesk workspace; build plugin crates as `cdylib` for dynamic loading or as a normal executable for stdio transport.

## Dynamic library (`.dll` / `.dylib`)

Implement `MusicDeskSourcePlugin` and `Default`, then export the C ABI from your library root:

```rust,ignore
use musicdesk_plugin_sdk::{export_musicdesk_plugin, MusicDeskSourcePlugin};

#[derive(Default)]
struct ExampleSource;

impl MusicDeskSourcePlugin for ExampleSource {
    fn manifest(&self) -> musicdesk_plugin_sdk::PluginManifest {
        todo!("return this plugin's manifest")
    }
}

export_musicdesk_plugin!(ExampleSource);
```

Set the plugin crate's library target to `crate-type = ["cdylib"]`. The exported ABI contains `musicdesk_plugin_abi_version`, `musicdesk_plugin_manifest_json`, `musicdesk_plugin_invoke_json`, and `musicdesk_plugin_free_string`. Strings returned by the SDK must be released with the matching free function from the same loaded library.

## Standalone stdio executable

Implement the same trait, construct the plugin in `main`, and call `run_stdio_plugin(&plugin)`. The process reads one JSON `PluginRequest` per stdin line and writes and flushes one JSON `PluginResponse` per stdout line. Applications that need an embedded transport can instead call `run_reader_writer(plugin, reader, writer)`.

Requests use `method`, `argument`, and `config`. Supported method names are `manifest`, `inspect`, `searchSongs`, `getLyrics`, `searchCovers`, and `musicUrl`. Unsupported trait methods return a structured error response by default.
