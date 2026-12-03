use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};

pub const MUSICDESK_PLUGIN_ABI_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PluginCapability {
    #[serde(rename = "musicUrl")]
    MusicUrl,
    #[serde(rename = "searchSongs")]
    SearchSongs,
    #[serde(rename = "getLyrics")]
    GetLyrics,
    #[serde(rename = "searchCovers")]
    SearchCovers,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginConfigField {
    pub key: String,
    pub label: String,
    pub secret: bool,
    pub required: bool,
    pub placeholder: Option<String>,
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub abi_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: Option<String>,
    pub capabilities: Vec<String>,
    pub config_fields: Vec<PluginConfigField>,
    pub sources: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginRequest {
    pub method: String,
    pub argument: Value,
    pub config: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginResponse {
    pub ok: bool,
    pub value: Option<Value>,
    pub error: Option<String>,
}

impl PluginResponse {
    pub fn ok(value: Value) -> Self {
        Self {
            ok: true,
            value: Some(value),
            error: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            value: None,
            error: Some(message.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongRecord {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: Option<u64>,
    pub cover_url: Option<String>,
    pub platform: String,
    pub qualities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricRecord {
    pub lyric: String,
    pub translation: Option<String>,
    pub romanization: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoverRecord {
    pub url: String,
    pub title: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioUrlRecord {
    pub url: String,
    pub quality: Option<String>,
    pub bitrate: Option<u64>,
    pub format: String,
    pub size_bytes: Option<u64>,
}

pub trait MusicDeskSourcePlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    fn search_songs(
        &self,
        _keyword: &str,
        _page: u32,
        _page_size: u32,
        _config: &Value,
    ) -> Result<Vec<SongRecord>, String> {
        Err("searchSongs not supported".into())
    }

    fn get_lyrics(&self, _song: &Value, _config: &Value) -> Result<LyricRecord, String> {
        Err("getLyrics not supported".into())
    }

    fn search_covers(
        &self,
        _keyword: &str,
        _song: &Value,
        _config: &Value,
    ) -> Result<Vec<CoverRecord>, String> {
        Err("searchCovers not supported".into())
    }

    fn music_url(
        &self,
        _song: &Value,
        _quality: &str,
        _config: &Value,
    ) -> Result<AudioUrlRecord, String> {
        Err("musicUrl not supported".into())
    }
}

pub fn dispatch_request<P: MusicDeskSourcePlugin>(
    plugin: &P,
    request: PluginRequest,
) -> PluginResponse {
    let PluginRequest {
        method,
        argument,
        config,
    } = request;

    let result = match method.as_str() {
        "manifest" | "inspect" => {
            serde_json::to_value(plugin.manifest()).map_err(|error| error.to_string())
        }
        "searchSongs" => {
            let keyword = string_argument(&argument, &["keyword", "query"]);
            let Some(keyword) = keyword else {
                return PluginResponse::err("searchSongs requires a keyword");
            };
            let page = u32_argument(&argument, &["page"]).unwrap_or(1);
            let page_size = u32_argument(&argument, &["page_size", "pageSize"]).unwrap_or(20);
            plugin
                .search_songs(keyword, page, page_size, &config)
                .and_then(to_value)
        }
        "getLyrics" => plugin
            .get_lyrics(song_argument(&argument), &config)
            .and_then(to_value),
        "searchCovers" => {
            let keyword = string_argument(&argument, &["keyword", "query"]).unwrap_or_default();
            plugin
                .search_covers(keyword, song_argument(&argument), &config)
                .and_then(to_value)
        }
        "musicUrl" => {
            let Some(quality) = string_argument(&argument, &["quality"]) else {
                return PluginResponse::err("musicUrl requires a quality");
            };
            plugin
                .music_url(song_argument(&argument), quality, &config)
                .and_then(to_value)
        }
        _ => return PluginResponse::err(format!("unknown method: {method}")),
    };

    match result {
        Ok(value) => PluginResponse::ok(value),
        Err(error) => PluginResponse::err(error),
    }
}

fn string_argument<'a>(argument: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| argument.get(*key).and_then(Value::as_str))
}

fn u32_argument(argument: &Value, keys: &[&str]) -> Option<u32> {
    keys.iter()
        .find_map(|key| argument.get(*key).and_then(Value::as_u64))
        .and_then(|value| u32::try_from(value).ok())
}

fn song_argument(argument: &Value) -> &Value {
    argument.get("song").unwrap_or(argument)
}

fn to_value<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

pub fn run_stdio_plugin<P: MusicDeskSourcePlugin>(plugin: &P) -> io::Result<()> {
    run_reader_writer(plugin, io::stdin().lock(), io::stdout().lock())
}

pub fn run_reader_writer<P, R, W>(plugin: &P, reader: R, mut writer: W) -> io::Result<()>
where
    P: MusicDeskSourcePlugin,
    R: Read,
    W: Write,
{
    for line in BufReader::new(reader).lines() {
        let line = line?;
        let response = match serde_json::from_str::<PluginRequest>(&line) {
            Ok(request) => dispatch_request(plugin, request),
            Err(error) => PluginResponse::err(format!("invalid request: {error}")),
        };
        serde_json::to_writer(&mut writer, &response)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}

pub fn into_c_string(value: String) -> *mut std::ffi::c_char {
    let value = value.replace('\0', "\\0");
    std::ffi::CString::new(value).map_or(std::ptr::null_mut(), std::ffi::CString::into_raw)
}

/// Releases a string previously returned by [`into_c_string`].
///
/// # Safety
/// `ptr` must be null or a live pointer returned by [`into_c_string`] exactly once.
pub unsafe fn free_c_string(ptr: *mut std::ffi::c_char) {
    if !ptr.is_null() {
        // SAFETY: The caller guarantees this is a live pointer from into_c_string.
        drop(unsafe { std::ffi::CString::from_raw(ptr) });
    }
}

#[doc(hidden)]
pub fn response_json(response: PluginResponse) -> String {
    serde_json::to_string(&response).unwrap_or_else(|_| {
        r#"{"ok":false,"value":null,"error":"response serialization failed"}"#.into()
    })
}

#[macro_export]
macro_rules! export_musicdesk_plugin {
    ($plugin_type:ty) => {
        fn __musicdesk_plugin_instance() -> &'static $plugin_type {
            static INSTANCE: std::sync::OnceLock<$plugin_type> = std::sync::OnceLock::new();
            INSTANCE.get_or_init(<$plugin_type as std::default::Default>::default)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn musicdesk_plugin_abi_version() -> u32 {
            $crate::MUSICDESK_PLUGIN_ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn musicdesk_plugin_manifest_json() -> *mut std::ffi::c_char {
            let output = std::panic::catch_unwind(|| {
                serde_json::to_string(&__musicdesk_plugin_instance().manifest()).unwrap_or_else(
                    |error| $crate::response_json($crate::PluginResponse::err(error.to_string())),
                )
            })
            .unwrap_or_else(|_| {
                $crate::response_json($crate::PluginResponse::err("plugin panicked"))
            });
            $crate::into_c_string(output)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn musicdesk_plugin_invoke_json(
            req_ptr: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_char {
            if req_ptr.is_null() {
                return $crate::into_c_string($crate::response_json($crate::PluginResponse::err(
                    "request pointer is null",
                )));
            }

            let response = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: The ABI contract requires a valid NUL-terminated request string.
                let request = unsafe { std::ffi::CStr::from_ptr(req_ptr) };
                let request = request
                    .to_str()
                    .map_err(|error| format!("request is not UTF-8: {error}"))?;
                let request: $crate::PluginRequest = serde_json::from_str(request)
                    .map_err(|error| format!("invalid request: {error}"))?;
                Ok::<_, String>($crate::dispatch_request(
                    __musicdesk_plugin_instance(),
                    request,
                ))
            }));
            let response = match response {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => $crate::PluginResponse::err(error),
                Err(_) => $crate::PluginResponse::err("plugin panicked"),
            };
            $crate::into_c_string($crate::response_json(response))
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn musicdesk_plugin_free_string(ptr: *mut std::ffi::c_char) {
            // SAFETY: The host must pass a string previously returned by this plugin.
            unsafe { $crate::free_c_string(ptr) };
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FixturePlugin;

    impl MusicDeskSourcePlugin for FixturePlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                abi_version: MUSICDESK_PLUGIN_ABI_VERSION,
                id: "fixture".into(),
                name: "Fixture".into(),
                version: "1.0.0".into(),
                author: "MusicDesk".into(),
                description: "Test source".into(),
                homepage: None,
                capabilities: vec!["searchSongs".into()],
                config_fields: Vec::new(),
                sources: json!({}),
            }
        }

        fn search_songs(
            &self,
            keyword: &str,
            page: u32,
            page_size: u32,
            _config: &Value,
        ) -> Result<Vec<SongRecord>, String> {
            Ok(vec![SongRecord {
                id: format!("{keyword}:{page}:{page_size}"),
                title: keyword.into(),
                artist: "Artist".into(),
                album: "Album".into(),
                duration_ms: Some(90_000),
                cover_url: None,
                platform: "fixture".into(),
                qualities: vec!["standard".into()],
            }])
        }
    }

    #[derive(Default)]
    struct PanicPlugin;

    impl MusicDeskSourcePlugin for PanicPlugin {
        fn manifest(&self) -> PluginManifest {
            FixturePlugin::default().manifest()
        }

        fn search_songs(
            &self,
            _keyword: &str,
            _page: u32,
            _page_size: u32,
            _config: &Value,
        ) -> Result<Vec<SongRecord>, String> {
            panic!("simulated plugin panic")
        }
    }

    export_musicdesk_plugin!(PanicPlugin);

    #[test]
    fn dispatches_manifest_search_and_unsupported_methods() {
        let plugin = FixturePlugin::default();
        let manifest = dispatch_request(
            &plugin,
            PluginRequest {
                method: "manifest".into(),
                argument: Value::Null,
                config: json!({}),
            },
        );
        assert!(manifest.ok);
        assert_eq!(manifest.value.unwrap()["id"], "fixture");

        let songs = dispatch_request(
            &plugin,
            PluginRequest {
                method: "searchSongs".into(),
                argument: json!({"keyword":"Song", "page":2, "pageSize":5}),
                config: json!({}),
            },
        );
        assert!(songs.ok);
        assert_eq!(songs.value.unwrap()[0]["id"], "Song:2:5");

        let unsupported = dispatch_request(
            &plugin,
            PluginRequest {
                method: "getLyrics".into(),
                argument: json!({"song":{"id":"1"}}),
                config: json!({}),
            },
        );
        assert_eq!(
            unsupported.error.as_deref(),
            Some("getLyrics not supported")
        );
    }

    #[test]
    fn stdio_json_rpc_handles_multiple_lines_and_invalid_json() {
        let input = concat!(
            "{\"method\":\"searchSongs\",\"argument\":{\"keyword\":\"A\"},\"config\":{}}\n",
            "not-json\n"
        );
        let mut output = Vec::new();
        run_reader_writer(&FixturePlugin::default(), input.as_bytes(), &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        let responses = output.lines().collect::<Vec<_>>();
        assert_eq!(responses.len(), 2);
        let first: PluginResponse = serde_json::from_str(responses[0]).unwrap();
        assert!(first.ok);
        assert_eq!(first.value.unwrap()[0]["title"], "A");
        let second: PluginResponse = serde_json::from_str(responses[1]).unwrap();
        assert!(!second.ok);
    }

    #[test]
    fn c_string_helpers_round_trip_and_null_free_is_safe() {
        let ptr = into_c_string("MusicDesk SDK".into());
        assert!(!ptr.is_null());
        // SAFETY: ptr is returned by into_c_string and remains live until free_c_string.
        let decoded = unsafe { std::ffi::CStr::from_ptr(ptr) };
        assert_eq!(decoded.to_str().unwrap(), "MusicDesk SDK");
        // SAFETY: ptr is a live pointer returned by into_c_string.
        unsafe { free_c_string(ptr) };
        // SAFETY: free_c_string explicitly accepts null.
        unsafe { free_c_string(std::ptr::null_mut()) };
    }

    #[test]
    fn abi_macro_encodes_responses_and_contains_plugin_panics() {
        let request = CStringRequest::new(json!({
            "method":"searchSongs",
            "argument":{"keyword":"Panic"},
            "config":{}
        }));
        let response_ptr = musicdesk_plugin_invoke_json(request.as_ptr());
        // SAFETY: The exported ABI returns an owned NUL-terminated C string.
        let response = unsafe { std::ffi::CStr::from_ptr(response_ptr) };
        let response: PluginResponse = serde_json::from_str(response.to_str().unwrap()).unwrap();
        assert_eq!(response.error.as_deref(), Some("plugin panicked"));
        // SAFETY: response_ptr was returned by this plugin's ABI.
        musicdesk_plugin_free_string(response_ptr);

        let null_response = musicdesk_plugin_invoke_json(std::ptr::null());
        // SAFETY: The exported ABI returns an owned string for a null request.
        let response = unsafe { std::ffi::CStr::from_ptr(null_response) };
        let response: PluginResponse = serde_json::from_str(response.to_str().unwrap()).unwrap();
        assert_eq!(response.error.as_deref(), Some("request pointer is null"));
        // SAFETY: null_response was returned by this plugin's ABI.
        musicdesk_plugin_free_string(null_response);

        assert_eq!(musicdesk_plugin_abi_version(), MUSICDESK_PLUGIN_ABI_VERSION);
        let manifest_ptr = musicdesk_plugin_manifest_json();
        // SAFETY: The exported ABI returns an owned NUL-terminated C string.
        let manifest = unsafe { std::ffi::CStr::from_ptr(manifest_ptr) };
        let manifest: PluginManifest = serde_json::from_str(manifest.to_str().unwrap()).unwrap();
        assert_eq!(manifest.id, "fixture");
        // SAFETY: manifest_ptr was returned by this plugin's ABI.
        musicdesk_plugin_free_string(manifest_ptr);
    }

    struct CStringRequest(std::ffi::CString);

    impl CStringRequest {
        fn new(value: Value) -> Self {
            Self(std::ffi::CString::new(value.to_string()).unwrap())
        }

        fn as_ptr(&self) -> *const std::ffi::c_char {
            self.0.as_ptr()
        }
    }
}
