//! User-installed JavaScript sources. No filesystem/process APIs are exposed to scripts.
pub(crate) mod bridge;
pub(crate) mod builtin_registry;
mod engine;
pub(crate) mod http_adapter;
pub(crate) mod install;
pub(crate) mod lyrico;
mod lyrico_cache;
pub(crate) mod native;
pub(crate) mod ui;
use anyhow::{Context, Result, bail};
#[cfg(any(debug_assertions, test))]
pub use install::update_due;
pub use install::update_selected;
#[cfg(debug_assertions)]
pub(crate) use install::{PluginImport, import};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Lx,
    Lyrico,
    #[serde(alias = "Folium")]
    FoliumSource,
    NativeRust,
    HttpAdapter,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub custom_name: Option<String>,
    pub version: String,
    pub kind: Kind,
    pub enabled: bool,
    pub capabilities: Vec<String>,
    pub disabled_capabilities: Vec<String>,
    #[serde(default)]
    pub disabled_sub_sources: Vec<String>,
    pub sources: Value,
    pub config: Value,
    pub manifest: Value,
    pub script: String,
    pub subscription: Option<String>,
    pub auto_update: bool,
    pub interval_hours: u64,
    pub checked_at: u64,
    pub updated_at: u64,
    pub last_error: Option<String>,
    #[serde(default)]
    pub package_id: String,
    #[serde(default)]
    pub package_name: String,
}
pub(crate) fn is_generic_package_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || matches!(
            lower.as_str(),
            "latest.js"
                | "index.js"
                | "source.js"
                | "main.js"
                | "plugin.js"
                | "script.js"
                | "latest"
                | "index"
                | "main"
        )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubSourceInfo {
    pub code: String,
    pub raw_key: String,
    pub platform: String,
    pub label: String,
    pub qualities: Vec<String>,
    pub supports_search: bool,
    pub enabled: bool,
}

pub fn sub_source_key(plugin_id: &str, code: &str) -> String {
    format!("{plugin_id}:{}", code.trim().to_ascii_lowercase())
}

pub fn split_sub_source_key(key: &str) -> Option<(&str, &str)> {
    if key.starts_with("builtin:") {
        return None;
    }
    let (plugin_id, code) = key.split_once(':')?;
    if plugin_id.is_empty() || code.is_empty() {
        return None;
    }
    Some((plugin_id, code))
}

pub fn sub_source_label(code: &str, source_obj: Option<&Value>) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "wy" => "网易云音乐".into(),
        "tx" => "QQ 音乐".into(),
        "kg" => "酷狗音乐".into(),
        "kw" => "酷我音乐".into(),
        "mg" => "咪咕音乐".into(),
        _ => source_obj
            .and_then(|v| v["name"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| code.trim())
            .to_owned(),
    }
}

fn sub_source_platform(code: &str) -> String {
    match code {
        "wy" => "netease".into(),
        "tx" => "qq".into(),
        "kg" => "kugou".into(),
        "kw" => "kuwo".into(),
        "mg" => "migu".into(),
        other => other.to_owned(),
    }
}

fn source_obj_has_action(obj: &Value, action: &str) -> bool {
    obj.get("actions")
        .and_then(Value::as_array)
        .is_some_and(|actions| actions.iter().any(|item| item.as_str() == Some(action)))
}

fn source_obj_qualities(obj: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for quality in ["qualitys", "qualities"]
        .into_iter()
        .filter_map(|key| obj.get(key).and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|quality| !quality.is_empty())
    {
        if !out.iter().any(|existing: &String| existing == quality) {
            out.push(quality.to_owned());
        }
    }
    out
}

impl Plugin {
    pub fn display_name(&self) -> &str {
        self.custom_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.name)
    }
    pub fn group_key(&self) -> String {
        if !self.package_id.is_empty() {
            return self.package_id.clone();
        }
        self.subscription
            .clone()
            .unwrap_or_else(|| match self.kind {
                Kind::Lx => "legacy-lx".into(),
                Kind::Lyrico => "legacy-lyrico".into(),
                Kind::FoliumSource => "legacy-folium-source".into(),
                Kind::NativeRust => "native-rust".into(),
                Kind::HttpAdapter => "http-adapter".into(),
            })
    }
    pub fn group_name(&self) -> String {
        let pkg = self.package_name.trim();
        let display = self.display_name().trim();
        if !pkg.is_empty() {
            if !is_generic_package_name(pkg) {
                return self.package_name.clone();
            }
            if !display.is_empty() && !is_generic_package_name(display) {
                return display.to_owned();
            }
        }
        if let Some(url) = &self.subscription {
            if url.contains("Replica0110/Lyrico-Plugins") {
                return "Lyrico Plugins".into();
            }
            if let Ok(parsed) = reqwest::Url::parse(url)
                && let Some(segments) = parsed.path_segments()
            {
                let parts: Vec<&str> = segments.filter(|s| !s.is_empty()).collect();
                if let Some(&last) = parts.last() {
                    if !is_generic_package_name(last) {
                        return last.to_owned();
                    }
                    if !display.is_empty() && !is_generic_package_name(display) {
                        return display.to_owned();
                    }
                    if parts.len() >= 2 {
                        return parts[parts.len() - 2].to_owned();
                    }
                }
            }
            return "网络订阅".into();
        }
        match self.kind {
            Kind::Lx => "LX · 历史导入".into(),
            Kind::Lyrico => "Lyrico · 历史导入".into(),
            Kind::FoliumSource => "Folium 音源".into(),
            Kind::NativeRust => "Rust 原生插件".into(),
            Kind::HttpAdapter => "HTTP 协议适配器".into(),
        }
    }
    pub fn set_source_enabled(&mut self, capability: &str, enabled: bool) {
        if enabled {
            self.enabled = true;
            self.disabled_capabilities.retain(|c| c != capability);
        } else if !self.disabled_capabilities.iter().any(|c| c == capability) {
            self.disabled_capabilities.push(capability.into());
        }
    }
    pub fn toggle_source(&mut self, capability: &str) {
        let enable = !self.enabled || self.disabled_capabilities.iter().any(|c| c == capability);
        self.set_source_enabled(capability, enable);
    }
    pub fn supports(&self, capability: &str) -> bool {
        self.enabled
            && self.capabilities.iter().any(|c| c == capability)
            && !self.disabled_capabilities.iter().any(|c| c == capability)
    }
    pub fn source_entry(&self, code: &str) -> Option<(&str, &Value)> {
        self.source_entry_matching(code, Value::is_object)
    }
    fn source_entry_matching(
        &self,
        code: &str,
        matches: impl Fn(&Value) -> bool,
    ) -> Option<(&str, &Value)> {
        let map = self.sources.as_object()?;
        if let Some((key, value)) = map.get_key_value(code)
            && matches(value)
        {
            return Some((key.as_str(), value));
        }
        let trimmed = code.trim();
        map.iter().find_map(|(key, value)| {
            (key.trim().eq_ignore_ascii_case(trimmed) && matches(value))
                .then_some((key.as_str(), value))
        })
    }
    fn music_source_entry(&self, code: &str) -> Option<(&str, &Value)> {
        self.source_entry_matching(code, |source| source_obj_has_action(source, "musicUrl"))
    }
    pub fn declared_sub_sources(&self) -> Vec<SubSourceInfo> {
        if self.kind != Kind::Lx {
            return Vec::new();
        }
        let Some(map) = self.sources.as_object() else {
            return Vec::new();
        };
        let mut entries = std::collections::BTreeMap::new();
        for (raw_key, source) in map {
            let code = raw_key.trim().to_ascii_lowercase();
            if !code.is_empty() && source_obj_has_action(source, "musicUrl") {
                if raw_key == &code {
                    entries.insert(code, (raw_key, source));
                } else {
                    entries.entry(code).or_insert((raw_key, source));
                }
            }
        }
        let standard = ["wy", "tx", "kg", "kw", "mg"]
            .into_iter()
            .filter_map(|code| entries.remove_entry(code))
            .collect::<Vec<_>>();
        let search_allowed = !self.disabled_capabilities.iter().any(|c| c == "search");
        standard
            .into_iter()
            .chain(entries)
            .map(|(code, (raw_key, source))| SubSourceInfo {
                platform: sub_source_platform(&code),
                label: sub_source_label(&code, Some(source)),
                qualities: source_obj_qualities(source),
                supports_search: source_obj_has_action(source, "search") && search_allowed,
                enabled: self.sub_source_enabled(&code),
                code,
                raw_key: raw_key.clone(),
            })
            .collect()
    }
    pub fn sub_source_enabled(&self, code: &str) -> bool {
        let trimmed = code.trim();
        self.supports("musicUrl")
            && !self
                .disabled_sub_sources
                .iter()
                .any(|c| c.trim().eq_ignore_ascii_case(trimmed))
    }
    pub fn toggle_sub_source(&mut self, code: &str) {
        let norm = code.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return;
        }
        let disabled = !self.enabled
            || self.disabled_capabilities.iter().any(|c| c == "musicUrl")
            || self
                .disabled_sub_sources
                .iter()
                .any(|c| c.trim().eq_ignore_ascii_case(&norm));
        self.set_sub_source_enabled(&norm, disabled);
    }
    pub fn set_sub_source_enabled(&mut self, code: &str, enabled: bool) {
        let norm = code.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return;
        }
        if enabled {
            self.disabled_sub_sources
                .retain(|c| !c.trim().eq_ignore_ascii_case(&norm));
            if !self.enabled || self.disabled_capabilities.iter().any(|c| c == "musicUrl") {
                self.enabled = true;
                self.disabled_capabilities.retain(|c| c != "musicUrl");
            }
        } else if !self
            .disabled_sub_sources
            .iter()
            .any(|c| c.trim().eq_ignore_ascii_case(&norm))
        {
            self.disabled_sub_sources.push(norm);
        }
    }
    pub fn set_all_sub_sources_enabled(&mut self, enabled: bool) {
        if enabled {
            self.disabled_sub_sources.clear();
            self.enabled = true;
            self.disabled_capabilities.retain(|c| c != "musicUrl");
        } else {
            self.disabled_sub_sources = self
                .declared_sub_sources()
                .into_iter()
                .map(|sub| sub.code)
                .collect();
        }
    }
    pub fn has_active_music_source(&self) -> bool {
        if !self.supports("musicUrl") {
            return false;
        }
        if self.kind == Kind::Lx {
            let subs = self.declared_sub_sources();
            subs.is_empty() || subs.iter().any(|sub| sub.enabled)
        } else {
            true
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub plugins: Vec<Plugin>,
    #[serde(default)]
    pub source_orders: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub disabled_sources: Vec<String>,
}
static STORE: OnceLock<Mutex<Catalog>> = OnceLock::new();
static CATALOG_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn current_catalog_generation() -> u64 {
    CATALOG_GENERATION.load(std::sync::atomic::Ordering::Acquire)
}

fn bump_catalog_generation() {
    CATALOG_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

#[derive(Default)]
struct SongLookupCache {
    generation: u64,
    labels: std::collections::HashMap<(&'static str, &'static str, &'static str, String), String>,
    source_keys: std::collections::HashMap<(&'static str, &'static str, String), String>,
}

thread_local! {
    static SONG_LOOKUP_CACHE: std::cell::RefCell<SongLookupCache> =
        std::cell::RefCell::new(SongLookupCache::default());
}
pub fn root() -> PathBuf {
    crate::settings::settings_path()
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("plugins")
}
fn store() -> &'static Mutex<Catalog> {
    STORE.get_or_init(|| {
        Mutex::new(
            std::fs::read(root().join("catalog.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
        )
    })
}
/// Debug fixtures only: adds a plugin to the in-memory catalog so acceptance
/// screenshots can render plugin rows without running a real import.
#[cfg(any(test, debug_assertions))]
pub(crate) fn seed_test_plugin(plugin: Plugin) {
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    if !state.plugins.iter().any(|item| item.id == plugin.id) {
        state.plugins.push(plugin);
        bump_catalog_generation();
    }
}
pub(crate) fn installed(id: &str) -> Option<Plugin> {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .find(|p| p.id == id && p.enabled)
        .cloned()
}
pub(crate) fn enabled_plugins(capability: &str) -> Vec<Plugin> {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .filter(|p| p.supports(capability))
        .cloned()
        .collect()
}
pub(crate) fn market_versions() -> Vec<(String, String, String, bool)> {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .map(|p| {
            (
                p.id.clone(),
                p.group_key(),
                p.version.clone(),
                p.subscription.is_some(),
            )
        })
        .collect()
}

pub fn catalog() -> Catalog {
    store().lock().unwrap_or_else(|e| e.into_inner()).clone()
}
#[allow(dead_code)]
pub fn builtin_source_summaries() -> Vec<Value> {
    builtin_registry::all()
        .iter()
        .map(builtin_registry::descriptor_json)
        .collect()
}
fn summary_manifest(plugin: &Plugin) -> Value {
    // Localized labels are already in the manifest. Leave the potentially large
    // runtime dictionaries and include lists in the execution/export catalog.
    if plugin.kind == Kind::Lyrico
        && let Some(manifest) = plugin.manifest.as_object()
    {
        return Value::Object(
            manifest
                .iter()
                .filter(|(key, _)| {
                    !matches!(key.as_str(), "strings" | "i18n" | "_musicdesk_includes")
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        );
    }
    plugin.manifest.clone()
}

/// UI reads descriptors without copying up to 32 MiB of executable script each frame.
pub fn summaries() -> Catalog {
    let c = store().lock().unwrap_or_else(|e| e.into_inner());
    Catalog {
        version: c.version,
        source_orders: c.source_orders.clone(),
        disabled_sources: c.disabled_sources.clone(),
        plugins: c
            .plugins
            .iter()
            .map(|p| Plugin {
                package_id: p.package_id.clone(),
                package_name: p.package_name.clone(),
                id: p.id.clone(),
                name: p.name.clone(),
                custom_name: p.custom_name.clone(),
                version: p.version.clone(),
                kind: p.kind.clone(),
                enabled: p.enabled,
                capabilities: p.capabilities.clone(),
                disabled_capabilities: p.disabled_capabilities.clone(),
                disabled_sub_sources: p.disabled_sub_sources.clone(),
                sources: p.sources.clone(),
                config: p.config.clone(),
                manifest: summary_manifest(p),
                script: String::new(),
                subscription: p.subscription.clone(),
                auto_update: p.auto_update,
                interval_hours: p.interval_hours,
                checked_at: p.checked_at,
                updated_at: p.updated_at,
                last_error: p.last_error.clone(),
            })
            .collect(),
    }
}
pub fn change(f: impl FnOnce(&mut Catalog)) -> Result<()> {
    change_catalog(|catalog| {
        f(catalog);
        Ok(())
    })
}
pub(crate) fn change_catalog(f: impl FnOnce(&mut Catalog) -> Result<()>) -> Result<()> {
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    let mut next = state.clone();
    f(&mut next)?;
    next.version = 1;
    if next.plugins.len() > 64 {
        bail!("最多安装 64 个来源，请先移除不需要的来源");
    }
    if next.plugins.iter().map(|p| p.script.len()).sum::<usize>() > 32 * 1024 * 1024 {
        bail!("已安装来源脚本总量超过 32 MB");
    }
    std::fs::create_dir_all(root())?;
    let temp = root().join("catalog.tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(&next)?)?;
    // Windows rename replaces an existing file atomically on supported filesystems.
    std::fs::rename(&temp, root().join("catalog.json"))?;
    *state = next;
    bump_catalog_generation();
    Ok(())
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn has(cap: &str) -> bool {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .any(|p| p.supports(cap))
}
pub fn has_music_search_plugin() -> bool {
    has("musicUrl")
}
pub fn rename_plugin(id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.chars().count() > 100 || name.chars().any(char::is_control) {
        bail!("来源名称须为 100 字以内且不能包含控制字符");
    }
    change_catalog(|catalog| {
        let plugin = catalog
            .plugins
            .iter_mut()
            .find(|plugin| plugin.id == id)
            .context("来源已移除")?;
        plugin.custom_name = (!name.is_empty()).then(|| name.to_owned());
        Ok(())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHealth {
    pub plugin_id: String,
    pub plugin_name: String,
    pub consecutive_failures: u32,
    pub last_error: String,
    pub sub_source_code: Option<String>,
    pub health_key: String,
}

static PLUGIN_HEALTH: OnceLock<Mutex<std::collections::HashMap<String, (u32, String)>>> =
    OnceLock::new();

fn health_store() -> &'static Mutex<std::collections::HashMap<String, (u32, String)>> {
    PLUGIN_HEALTH.get_or_init(Default::default)
}

pub fn record_plugin_success(plugin_id: &str) {
    clear_health_entry(plugin_id);
}

fn clear_health_entry(key: &str) {
    if let Ok(mut map) = health_store().lock() {
        map.remove(key);
    }
}

pub fn record_plugin_failure(plugin_id: &str, error: &str) -> Option<PluginHealth> {
    record_health_failure(plugin_id, None, error)
}

pub fn record_sub_source_success(plugin_id: &str, code: &str) {
    reset_sub_source_health(plugin_id, code);
}

pub fn record_sub_source_failure(plugin_id: &str, code: &str, error: &str) -> Option<PluginHealth> {
    let code = code.trim().to_ascii_lowercase();
    if code.is_empty() {
        return None;
    }
    record_health_failure(plugin_id, Some(&code), error)
}

pub fn reset_sub_source_health(plugin_id: &str, code: &str) {
    clear_health_entry(&sub_source_key(plugin_id, code));
}

fn record_health_failure(plugin_id: &str, code: Option<&str>, error: &str) -> Option<PluginHealth> {
    let key = code.map_or_else(
        || plugin_id.to_owned(),
        |code| sub_source_key(plugin_id, code),
    );
    let (count, last_err) = {
        let mut map = health_store().lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(key.clone()).or_default();
        entry.0 = entry.0.saturating_add(1);
        entry.1 = error.chars().take(180).collect();
        (entry.0, entry.1.clone())
    };
    let catalog = store().lock().unwrap_or_else(|e| e.into_inner());
    let plugin = catalog.plugins.iter().find(|p| p.id == plugin_id)?;
    Some(plugin_health(plugin, key, code, count, last_err))
}

fn plugin_health(
    plugin: &Plugin,
    key: String,
    code: Option<&str>,
    failures: u32,
    error: String,
) -> PluginHealth {
    let name = plugin.display_name();
    let plugin_name = code.map_or_else(
        || name.to_owned(),
        |code| {
            let label = sub_source_label(code, plugin.music_source_entry(code).map(|(_, v)| v));
            format!("{name} · {label}")
        },
    );
    PluginHealth {
        plugin_id: plugin.id.clone(),
        plugin_name,
        consecutive_failures: failures,
        last_error: error,
        sub_source_code: code.map(str::to_owned),
        health_key: key,
    }
}

pub fn unhealthy_plugins(min_failures: u32) -> Vec<PluginHealth> {
    let counts = health_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if counts.is_empty() {
        return Vec::new();
    }
    let catalog = store().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for (key, (failures, error)) in counts {
        if failures < min_failures {
            continue;
        }
        let (plugin_id, code) =
            split_sub_source_key(&key).map_or((key.as_str(), None), |(id, code)| (id, Some(code)));
        if let Some(plugin) = catalog.plugins.iter().find(|p| p.id == plugin_id)
            && code.map_or_else(
                || plugin.supports("musicUrl"),
                |code| plugin.sub_source_enabled(code),
            )
        {
            out.push(plugin_health(plugin, key.clone(), code, failures, error));
        }
    }
    drop(catalog);
    out.sort_by(|a, b| {
        b.consecutive_failures
            .cmp(&a.consecutive_failures)
            .then_with(|| a.plugin_name.cmp(&b.plugin_name))
            .then_with(|| a.health_key.cmp(&b.health_key))
    });
    out
}

pub fn reset_plugin_health(plugin_id: &str) {
    if let Ok(mut map) = health_store().lock() {
        let prefix = format!("{plugin_id}:");
        map.retain(|key, _| key != plugin_id && !key.starts_with(&prefix));
    }
}

pub fn disable_plugin(plugin_id: &str) -> Result<()> {
    change_catalog(|catalog| {
        let plugin = catalog
            .plugins
            .iter_mut()
            .find(|p| p.id == plugin_id)
            .context("来源已移除")?;
        plugin.enabled = false;
        Ok(())
    })?;
    reset_plugin_health(plugin_id);
    Ok(())
}

pub fn disable_plugin_sub_source(plugin_id: &str, code: &str) -> Result<()> {
    if code.trim().is_empty() {
        bail!("子音源代码为空");
    }
    change_catalog(|catalog| {
        let plugin = catalog
            .plugins
            .iter_mut()
            .find(|p| p.id == plugin_id)
            .context("来源已移除")?;
        plugin.set_sub_source_enabled(code, false);
        Ok(())
    })?;
    reset_sub_source_health(plugin_id, code);
    Ok(())
}
#[derive(Serialize, Deserialize)]
pub struct Request {
    pub plugin: Plugin,
    pub method: String,
    pub argument: Value,
}
#[derive(Serialize, Deserialize)]
struct WorkerRequest {
    #[serde(flatten)]
    request: Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache: Option<lyrico_cache::State>,
}

#[derive(Serialize, Deserialize)]
pub struct Response {
    pub value: Option<Value>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache: Option<lyrico_cache::State>,
}
pub fn host_main() -> Result<()> {
    use std::io::{Read, Write};
    let mut data = Vec::new();
    std::io::stdin()
        .take(20 * 1024 * 1024)
        .read_to_end(&mut data)?;
    let input: WorkerRequest = serde_json::from_slice(&data)?;
    let share_cache = input.cache.is_some() && input.request.plugin.kind == Kind::Lyrico;
    let cache = std::rc::Rc::new(std::cell::RefCell::new(input.cache.unwrap_or_default()));
    let response = match engine::execute_cached(input.request, cache.clone()) {
        Ok(value) => Response {
            value: Some(value),
            error: None,
            cache: share_cache.then(|| cache.take()),
        },
        Err(error) => Response {
            value: None,
            error: Some(diagnostic(&error)),
            cache: None,
        },
    };
    std::io::stdout().write_all(&serde_json::to_vec(&response)?)?;
    Ok(())
}
#[cfg(not(test))]
fn invoke_sync(plugin: Plugin, method: &str, argument: Value) -> Result<Value> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--musicdesk-plugin-host")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let request = Request {
        plugin,
        method: method.into(),
        argument,
    };
    let session = lyrico_cache::Session::start(&request);
    let input = serde_json::to_vec(&WorkerRequest {
        request,
        cache: session.as_ref().map(lyrico_cache::Session::snapshot),
    })?;
    anyhow::ensure!(input.len() <= 20 * 1024 * 1024, "插件请求过大");
    let mut child = command.spawn()?;
    child
        .stdin
        .take()
        .context("plugin stdin")?
        .write_all(&input)?;
    let mut stdout = child.stdout.take().context("plugin stdout")?;
    // Drain concurrently so a full pipe cannot deadlock the worker.
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        stdout
            .by_ref()
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut b)
            .map(|_| b)
    });
    let deadline = Instant::now() + Duration::from_secs(35);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("插件工作进程异常退出");
            }
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            bail!("插件响应超时");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let bytes = reader
        .join()
        .map_err(|_| anyhow::anyhow!("插件输出读取失败"))??;
    if bytes.len() > 8 * 1024 * 1024 {
        bail!("插件输出过大");
    }
    let response: Response = serde_json::from_slice(&bytes)?;
    // JSON null is a valid "no matches" result for Lyrico API 1–3. Serde
    // deserializes Some(Value::Null) as None on the other side of the pipe.
    if let Some(error) = response.error {
        bail!("{error}");
    }
    if let (Some(session), Some(cache)) = (session, response.cache) {
        session.finish(cache);
    }
    Ok(response.value.unwrap_or(Value::Null))
}
#[cfg(test)]
fn invoke_sync(plugin: Plugin, method: &str, argument: Value) -> Result<Value> {
    let request = Request {
        plugin,
        method: method.into(),
        argument,
    };
    let session = lyrico_cache::Session::start(&request);
    let cache = std::rc::Rc::new(std::cell::RefCell::new(
        session
            .as_ref()
            .map(lyrico_cache::Session::snapshot)
            .unwrap_or_default(),
    ));
    let value = engine::execute_cached(request, cache.clone())?;
    if let Some(session) = session {
        session.finish(cache.take())
    }
    Ok(value)
}

pub async fn invoke(plugin: Plugin, method: &str, argument: Value) -> Result<Value> {
    invoke_with(plugin, method, argument, true).await
}

async fn invoke_with_explicit_config(
    plugin: Plugin,
    method: &str,
    argument: Value,
) -> Result<Value> {
    invoke_with(plugin, method, argument, false).await
}

async fn invoke_with(
    plugin: Plugin,
    method: &str,
    argument: Value,
    merge_credentials: bool,
) -> Result<Value> {
    static LIMIT: OnceLock<std::sync::Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let permit = LIMIT
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(4)))
        .clone()
        .acquire_owned()
        .await?;
    let method = method.to_string();
    if plugin.kind == Kind::HttpAdapter {
        let _permit = permit;
        let config = if merge_credentials {
            let config_plugin = plugin.clone();
            tokio::task::spawn_blocking(move || config_for(&config_plugin)).await?
        } else {
            argument
                .get("config")
                .cloned()
                .unwrap_or_else(|| plugin.config.clone())
        };
        let spec: http_adapter::HttpAdapterSpec =
            serde_json::from_value(plugin.manifest["httpAdapter"].clone())?;
        let vars = http_adapter_variables(&argument);
        let records = http_adapter::execute_endpoint(&spec, &method, &vars, &config).await?;
        return Ok(match method.as_str() {
            "searchSongs" | "searchCovers" => Value::Array(records),
            _ => records.into_iter().next().unwrap_or(Value::Null),
        });
    }
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut argument = argument;
        // Keyring reads are blocking Win32 calls. Keep them inside the same
        // bounded worker slot as the plugin invocation instead of running them
        // on an async runtime thread.
        if merge_credentials && argument.get("config").is_some() {
            argument["config"] = config_for(&plugin);
        }
        invoke_sync(plugin, &method, argument)
    })
    .await?
}

fn http_adapter_variables(argument: &Value) -> std::collections::BTreeMap<String, String> {
    let mut vars = std::collections::BTreeMap::new();
    for key in ["keyword", "page", "pageSize", "page_size", "quality"] {
        if let Some(value) = argument.get(key) {
            let text = value
                .as_str()
                .map(str::to_owned)
                .or_else(|| (!value.is_null()).then(|| value.to_string()));
            if let Some(text) = text {
                vars.insert(key.to_owned(), text);
            }
        }
    }
    if let Some(song) = argument.get("song") {
        for key in ["id", "title", "artist", "album"] {
            if let Some(value) = song.get(key) {
                let text = value
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| (!value.is_null()).then(|| value.to_string()));
                if let Some(text) = text {
                    vars.insert(format!("song.{key}"), text.clone());
                    vars.insert(key.to_owned(), text);
                }
            }
        }
    }
    vars
}

pub async fn test_http_adapter(
    spec: http_adapter::HttpAdapterSpec,
    capability: String,
    keyword: String,
    config: Value,
) -> http_adapter::EndpointTestReport {
    let vars = std::collections::BTreeMap::from([("keyword".to_owned(), keyword)]);
    http_adapter::test_endpoint(&spec, &capability, &vars, &config).await
}

#[allow(dead_code)]
pub fn upsert_http_adapter(spec: http_adapter::HttpAdapterSpec) -> Result<Plugin> {
    http_adapter::validate_spec(&spec)?;
    let capabilities = spec.endpoints.keys().cloned().collect::<Vec<_>>();
    let config_fields = spec
        .config_fields
        .iter()
        .map(|field| {
            json!({
                "key": field.key,
                "label": field.label,
                "type": if field.secret { "password" } else { "text" },
                "secret": field.secret,
                "required": field.required,
                "placeholder": field.placeholder,
                "defaultValue": if field.secret { Value::Null } else { json!(field.default_value) },
            })
        })
        .collect::<Vec<_>>();
    let mut manifest = json!({
        "id": spec.id,
        "name": spec.name,
        "versionName": spec.version,
        "description": spec.description,
        "capabilities": capabilities,
        "configFields": config_fields,
        "httpAdapter": serde_json::to_value(&spec)?,
    });
    let mut plugin = install::make_pub(Kind::HttpAdapter, manifest.clone(), String::new(), None)?;
    manifest["httpAdapter"] = serde_json::to_value(&spec)?;
    plugin.manifest = manifest;
    change_catalog(|catalog| {
        if let Some(existing) = catalog.plugins.iter_mut().find(|item| item.id == plugin.id) {
            plugin.enabled = existing.enabled;
            plugin.disabled_capabilities = existing.disabled_capabilities.clone();
            plugin.custom_name = existing.custom_name.clone();
            plugin.package_id = existing.package_id.clone();
            plugin.package_name = existing.package_name.clone();
            *existing = plugin.clone();
        } else {
            catalog.plugins.push(plugin.clone());
        }
        Ok(())
    })?;
    Ok(plugin)
}
pub(crate) use bridge::search_downloads_for_platform;
pub use bridge::{
    best_lyrics_ranked, is_plugin, metadata, search_downloads, search_tags, selected_lyrics,
};

pub(crate) fn credential_entry(id: &str) -> keyring::Result<keyring::Entry> {
    if let Some(directory) = crate::settings::test_data_directory() {
        use sha2::{Digest, Sha256};
        let scope = hex::encode(Sha256::digest(directory.to_string_lossy().as_bytes()));
        return keyring::Entry::new("MusicDesk.Plugins.Test", &format!("{}:{id}", &scope[..16]));
    }
    keyring::Entry::new("MusicDesk.Plugins", id)
}

pub fn save_plugin_config(id: &str, config: &Value) -> Result<()> {
    if !config.is_object() {
        bail!("插件配置必须是 JSON 对象");
    }
    let encoded = config.to_string();
    let map_error = |operation: &str, error: keyring::Error| {
        let reason = match error {
            keyring::Error::TooLong(_, limit) => format!("数据超过凭据库限制（{limit}）"),
            keyring::Error::NoDefaultStore => "无法初始化系统凭据库".into(),
            keyring::Error::NoStorageAccess(_) => {
                "系统拒绝访问凭据库，请确认当前账户可访问凭据管理器".into()
            }
            keyring::Error::NoEntry => "当前账户的凭据库中没有找到该条目".into(),
            keyring::Error::Invalid(_, _) => "凭据条目的参数无效".into(),
            keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(_, _) => {
                "已保存凭据的编码无效".into()
            }
            keyring::Error::Ambiguous(_) => "找到多个同名凭据".into(),
            keyring::Error::PlatformFailure(_) => "操作系统凭据库执行失败".into(),
            _ => "系统凭据库无法完成操作".into(),
        };
        anyhow::anyhow!("{operation}失败：{reason}")
    };
    let entry = credential_entry(id).map_err(|error| map_error("打开插件凭据", error))?;
    entry
        .set_password(&encoded)
        .map_err(|error| map_error("写入插件配置", error))?;
    let saved = entry
        .get_password()
        .map_err(|error| map_error("读回插件配置", error))?;
    if saved != encoded {
        bail!("插件配置读回不一致，请重试");
    }
    Ok(())
}

pub fn config_for(plugin: &Plugin) -> Value {
    merged_config(&plugin.id, &plugin.config)
}

fn merged_config(id: &str, defaults: &Value) -> Value {
    let mut config = defaults.as_object().cloned().unwrap_or_default();
    if let Some(saved) = credential_entry(id)
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
    {
        config.extend(saved);
    }
    Value::Object(config)
}

pub fn source_label(song: &crate::domain::Song) -> String {
    if !is_plugin(song) {
        return song.source_name.into();
    }
    let generation = current_catalog_generation();
    let cache_key = (
        song.provider_id,
        song.platform,
        song.source_name,
        song.id.clone(),
    );
    if let Some(hit) = SONG_LOOKUP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != generation {
            cache.generation = generation;
            cache.labels.clear();
            cache.source_keys.clear();
            return None;
        }
        cache.labels.get(&cache_key).cloned()
    }) {
        return hit;
    }
    let data = serde_json::from_str::<Value>(&song.id).unwrap_or_default();
    let label = data["sourceLabel"]
        .as_str()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(song.source_name);
    let resolved = store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .find(|p| p.id == data["plugin"])
        .map_or_else(
            || label.to_owned(),
            |p| format!("{} · {label}", p.display_name()),
        );
    SONG_LOOKUP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != current_catalog_generation() {
            return;
        }
        if cache.labels.len() >= 512 {
            cache.labels.clear();
        }
        cache.labels.insert(cache_key, resolved.clone());
    });
    resolved
}

#[cfg(test)]
mod tests {
    use super::{Kind, engine::tests::fixture};
    #[test]
    fn disabled_capabilities_and_plugin_cannot_be_selected() {
        let mut p = fixture("", Kind::Lyrico);
        p.capabilities = vec!["getLyrics".into(), "searchCovers".into()];
        assert!(p.supports("getLyrics"));
        p.disabled_capabilities.push("getLyrics".into());
        assert!(!p.supports("getLyrics"));
        assert!(p.supports("searchCovers"));
        p.enabled = false;
        assert!(!p.supports("searchCovers"));
    }

    #[test]
    fn song_lookup_cache_invalidates_when_catalog_generation_changes() {
        let plugin_id = "plugin-cache-test";
        let mut plugin = fixture("test-cache-plugin", Kind::Lx);
        plugin.id = plugin_id.into();
        plugin.name = "Old Plugin".into();
        {
            let mut state = super::store().lock().unwrap_or_else(|e| e.into_inner());
            state.plugins.retain(|p| p.id != plugin_id);
            state.plugins.push(plugin);
            super::bump_catalog_generation();
        }

        let song = crate::domain::Song {
            provider_id: "lx",
            platform: "tx",
            source_name: "QQ 音乐",
            id: serde_json::json!({
                "plugin": plugin_id,
                "sourceLabel": "QQ 音乐",
            })
            .to_string(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: Some(180),
            cover_url: None,
        };
        assert_eq!(super::source_label(&song), "Old Plugin · QQ 音乐");
        assert_eq!(super::song_source_key(&song), plugin_id);

        {
            let mut state = super::store().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = state.plugins.iter_mut().find(|p| p.id == plugin_id) {
                p.custom_name = Some("Renamed Plugin".into());
            }
            super::bump_catalog_generation();
        }
        assert_eq!(super::source_label(&song), "Renamed Plugin · QQ 音乐");

        let mut state = super::store().lock().unwrap_or_else(|e| e.into_inner());
        state.plugins.retain(|p| p.id != plugin_id);
        super::bump_catalog_generation();
    }
}

/// A stable capability key allows installed and built-in sources to share one policy.
pub fn builtin_key(index: usize) -> String {
    format!("builtin:{index}")
}
pub fn source_order(cap: &str, builtins: &[usize]) -> Vec<String> {
    ordered_sources(
        &store().lock().unwrap_or_else(|e| e.into_inner()),
        cap,
        builtins,
    )
}
fn ordered_sources(catalog: &Catalog, cap: &str, builtins: &[usize]) -> Vec<String> {
    let mut available = builtins.iter().map(|i| builtin_key(*i)).collect::<Vec<_>>();
    for plugin in catalog
        .plugins
        .iter()
        .filter(|p| p.capabilities.iter().any(|c| c == cap))
    {
        if cap == "musicUrl" {
            let subs = plugin.declared_sub_sources();
            if !subs.is_empty() {
                available.extend(subs.iter().map(|sub| sub_source_key(&plugin.id, &sub.code)));
                continue;
            }
        }
        available.push(plugin.id.clone());
    }
    let mut order = Vec::new();
    for key in catalog
        .source_orders
        .get(cap)
        .into_iter()
        .flatten()
        .chain(available.iter())
    {
        if available.contains(key) {
            if !order.contains(key) {
                order.push(key.clone());
            }
        } else if cap == "musicUrl" {
            for sub_key in &available {
                if split_sub_source_key(sub_key).is_some_and(|(id, _)| id == key)
                    && !order.contains(sub_key)
                {
                    order.push(sub_key.clone());
                }
            }
        }
    }
    order
}
pub fn source_rank(cap: &str, builtins: &[usize], key: &str) -> usize {
    source_order(cap, builtins)
        .iter()
        .position(|k| k == key)
        .unwrap_or(usize::MAX)
}
pub fn song_source_key(song: &crate::domain::Song) -> String {
    if !is_plugin(song) {
        return crate::tag_sources::PLATFORMS
            .iter()
            .position(|p| {
                *p == if song.provider_id == "chksz" {
                    "chksz"
                } else {
                    song.platform
                }
            })
            .map(builtin_key)
            .unwrap_or_default();
    }
    let generation = current_catalog_generation();
    let cache_key = (song.provider_id, song.platform, song.id.clone());
    if let Some(hit) = SONG_LOOKUP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != generation {
            cache.generation = generation;
            cache.labels.clear();
            cache.source_keys.clear();
            return None;
        }
        cache.source_keys.get(&cache_key).cloned()
    }) {
        return hit;
    }
    let resolved = serde_json::from_str::<Value>(&song.id)
        .ok()
        .and_then(|v| v["plugin"].as_str().map(str::to_owned))
        .unwrap_or_default();
    SONG_LOOKUP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != current_catalog_generation() {
            return;
        }
        if cache.source_keys.len() >= 512 {
            cache.source_keys.clear();
        }
        cache.source_keys.insert(cache_key, resolved.clone());
    });
    resolved
}
pub fn song_download_source_key(song: &crate::domain::Song) -> String {
    let key = song_source_key(song);
    if song.provider_id == "lx"
        && !key.trim().is_empty()
        && let Some(code) = bridge::song_lx_code(song)
    {
        return sub_source_key(&key, &code);
    }
    key
}

pub fn song_music_enabled(song: &crate::domain::Song) -> bool {
    if !is_plugin(song) {
        return true;
    }
    let key = song_source_key(song);
    let code = (song.provider_id == "lx")
        .then(|| bridge::song_lx_code(song))
        .flatten();
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .find(|p| p.id == key)
        .is_some_and(|p| match code {
            Some(code) => p.sub_source_enabled(&code),
            None => p.supports("musicUrl"),
        })
}
pub fn builtin_cover_enabled(index: usize) -> bool {
    !store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .disabled_sources
        .contains(&format!("searchCovers:{}", builtin_key(index)))
}
#[cfg(test)]
mod source_policy_tests {
    use super::{Catalog, Kind, Plugin, engine::tests::fixture, ordered_sources};
    use serde_json::json;

    fn chksz() -> Plugin {
        let mut plugin = fixture("", Kind::Lx);
        plugin.id = "chksz.sub-source-tests".into();
        plugin.name = "ChKSz".into();
        plugin.capabilities = vec!["musicUrl".into(), "search".into()];
        plugin.sources = json!({
            "kg": {"actions": ["musicUrl", "search"], "qualitys": ["320k"]},
            "tx": {"actions": ["musicUrl", "search"], "qualitys": ["flac"]},
            "wy": {"actions": ["musicUrl", "search"], "qualitys": ["flac", "320k"]},
        });
        plugin
    }

    #[test]
    fn chksz_sub_source_toggles_preserve_sibling_and_search_policies() {
        let mut plugin = chksz();
        assert_eq!(
            plugin
                .declared_sub_sources()
                .iter()
                .map(|sub| sub.code.as_str())
                .collect::<Vec<_>>(),
            ["wy", "tx", "kg"]
        );
        assert!(plugin.has_active_music_source());
        plugin.toggle_sub_source(" KG ");
        assert!(!plugin.sub_source_enabled("Kg"));
        assert!(plugin.sub_source_enabled("wy"));
        plugin.toggle_sub_source("kg");
        assert!(plugin.sub_source_enabled("kg"));
        plugin.set_all_sub_sources_enabled(false);
        assert!(!plugin.has_active_music_source());
        assert!(plugin.supports("musicUrl"));
        plugin.enabled = false;
        plugin.disabled_capabilities = vec!["search".into(), "musicUrl".into()];
        plugin.toggle_sub_source("\t");
        assert!(!plugin.enabled);
        plugin.toggle_sub_source("WY");
        assert!(plugin.sub_source_enabled("wy"));
        assert!(!plugin.sub_source_enabled("tx"));
        assert!(!plugin.declared_sub_sources()[0].supports_search);
        plugin.set_all_sub_sources_enabled(true);
        assert!(plugin.declared_sub_sources().iter().all(|sub| sub.enabled));
        assert_eq!(plugin.disabled_capabilities, ["search"]);
        plugin.sources = serde_json::Value::Null;
        assert!(plugin.has_active_music_source());
    }

    #[test]
    fn lx_declarations_normalize_and_skip_malformed_entries() {
        let mut plugin = chksz();
        plugin.sources = json!({
            "wy": {"actions": ["search"]},
            "WY": {"actions": ["musicUrl"], "qualitys": ["320k"]},
            "tx": {"actions": ["musicUrl"]},
            "local": {"actions": ["search"]},
            "null": null,
            "scalar": 4,
            "bad_actions": {"actions": "musicUrl"},
            "ZPlus": {"actions": ["musicUrl"]},
            "CUSTOM_HI": {"name": "ignored duplicate", "actions": ["musicUrl"]},
            "custom_hi": {"name": " 自定义无损 ", "actions": ["search", "musicUrl"],
                "qualitys": [" 320k "], "qualities": ["flac", null, 3, "", "flac", "320k"]},
        });
        assert_eq!(plugin.source_entry("wy").unwrap().0, "wy");
        assert_eq!(plugin.source_entry("zplus").unwrap().0, "ZPlus");
        assert_eq!(plugin.music_source_entry("wy").unwrap().0, "WY");
        assert!(plugin.source_entry("scalar").is_none());
        let subs = plugin.declared_sub_sources();
        assert_eq!(
            subs.iter().map(|sub| sub.code.as_str()).collect::<Vec<_>>(),
            ["wy", "tx", "custom_hi", "zplus"]
        );
        assert_eq!(subs[0].raw_key, "WY");
        assert_eq!(subs[0].platform, "netease");
        assert_eq!(subs[2].raw_key, "custom_hi");
        assert_eq!(subs[2].platform, "custom_hi");
        assert_eq!(subs[2].label, "自定义无损");
        assert_eq!(subs[2].qualities, ["320k", "flac"]);
        assert!(subs[2].supports_search);
        assert_eq!(super::split_sub_source_key("builtin:0"), None);
        assert_eq!(super::split_sub_source_key("chksz:"), None);
        assert_eq!(super::split_sub_source_key(":wy"), None);
        assert_eq!(
            super::split_sub_source_key("chksz:wy"),
            Some(("chksz", "wy"))
        );
    }

    #[test]
    fn music_source_order_expands_legacy_plugin_keys_in_place() {
        let mut plugin = chksz();
        plugin.id = "chksz".into();
        plugin.disabled_sub_sources.push("kg".into());
        let mut uninspected = chksz();
        uninspected.id = "uninspected".into();
        uninspected.sources = serde_json::Value::Null;
        let mut catalog = Catalog {
            plugins: vec![plugin, uninspected],
            ..Catalog::default()
        };
        assert_eq!(
            ordered_sources(&catalog, "musicUrl", &[]),
            ["chksz:wy", "chksz:tx", "chksz:kg", "uninspected"]
        );
        catalog.source_orders.insert(
            "musicUrl".into(),
            ["uninspected", "chksz:kg", "chksz", "removed", "chksz"]
                .map(str::to_owned)
                .to_vec(),
        );
        assert_eq!(
            ordered_sources(&catalog, "musicUrl", &[]),
            ["uninspected", "chksz:kg", "chksz:wy", "chksz:tx"]
        );
        assert_eq!(
            ordered_sources(&catalog, "search", &[]),
            ["chksz", "uninspected"]
        );
    }

    #[test]
    fn lx_health_counts_and_success_are_isolated_per_sub_source() {
        let plugin = chksz();
        let id = plugin.id.clone();
        super::seed_test_plugin(plugin);
        super::reset_plugin_health(&id);
        let _ = super::record_sub_source_failure(&id, "wy", "first failure");
        let _ = super::record_plugin_failure(&id, "plugin failure");
        for count in 1..=3 {
            let health = super::record_sub_source_failure(&id, " KG ", "HTTP 404").unwrap();
            assert_eq!(health.plugin_id, id);
            assert_eq!(health.sub_source_code.as_deref(), Some("kg"));
            assert_eq!(health.health_key, format!("{id}:kg"));
            assert_eq!(health.plugin_name, "ChKSz · 酷狗音乐");
            assert_eq!(health.consecutive_failures, count);
        }
        let unhealthy = super::unhealthy_plugins(3)
            .into_iter()
            .filter(|entry| entry.plugin_id == id)
            .collect::<Vec<_>>();
        assert_eq!(unhealthy.len(), 1);
        assert_eq!(unhealthy[0].sub_source_code.as_deref(), Some("kg"));
        super::record_sub_source_success(&id, "kg");
        assert!(
            super::unhealthy_plugins(3)
                .iter()
                .all(|entry| entry.plugin_id != id)
        );
        assert_eq!(
            super::record_sub_source_failure(&id, "wy", "second failure")
                .unwrap()
                .consecutive_failures,
            2
        );
        assert_eq!(
            super::record_sub_source_failure(&id, "kg", "first failure")
                .unwrap()
                .consecutive_failures,
            1
        );
        super::reset_plugin_health(&id);
        assert!(
            super::unhealthy_plugins(1)
                .iter()
                .all(|entry| entry.plugin_id != id)
        );
    }
    #[test]
    fn source_order_deduplicates_stale_entries_and_appends_new_sources() {
        let mut c = Catalog::default();
        c.source_orders.insert(
            "searchSongs".into(),
            vec!["builtin:2".into(), "removed".into(), "builtin:2".into()],
        );
        assert_eq!(
            ordered_sources(&c, "searchSongs", &[0, 1, 2]),
            vec!["builtin:2", "builtin:0", "builtin:1"]
        );
        assert_eq!(
            ordered_sources(&c, "getLyrics", &[1, 0]),
            vec!["builtin:1", "builtin:0"]
        );
    }
}

pub fn cover_enabled(song: &crate::domain::Song) -> bool {
    let key = song_source_key(song);
    if let Some(i) = key
        .strip_prefix("builtin:")
        .and_then(|i| i.parse::<usize>().ok())
    {
        return builtin_cover_enabled(i);
    }
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .any(|p| p.id == key && p.supports("searchCovers"))
}

#[cfg(test)]
mod source_toggle_tests {
    use super::{Kind, engine::tests::fixture};
    #[test]
    fn source_page_can_restore_disabled_plugin_without_changing_other_policies() {
        let mut p = fixture("", Kind::Lyrico);
        p.enabled = false;
        p.capabilities = vec![
            "searchSongs".into(),
            "getLyrics".into(),
            "searchCovers".into(),
        ];
        p.disabled_capabilities = vec!["searchSongs".into(), "searchCovers".into()];
        p.toggle_source("searchSongs");
        assert!(p.supports("searchSongs"));
        assert!(p.supports("getLyrics"));
        assert!(!p.supports("searchCovers"));
        p.toggle_source("searchSongs");
        assert!(!p.supports("searchSongs"));
        assert!(p.enabled);
        assert!(p.supports("getLyrics"));
    }
}

/// Keep actionable transport/format errors while excluding request addresses and parameters.
pub(crate) fn diagnostic(error: &anyhow::Error) -> String {
    for cause in error.chain() {
        if let Some(e) = cause.downcast_ref::<reqwest::Error>() {
            if e.is_timeout() {
                return "网络请求超时，请检查连接后重试".into();
            }
            if e.is_connect() {
                return "无法连接订阅服务器，请检查网络或代理".into();
            }
            if let Some(status) = e.status() {
                return format!(
                    "订阅服务器返回 HTTP {} {}",
                    status.as_u16(),
                    status.canonical_reason().unwrap_or_default()
                );
            }
            return "网络响应读取失败".into();
        }
        if let Some(e) = cause.downcast_ref::<std::io::Error>() {
            return format!("文件或进程操作失败：{}", e.kind());
        }
        if let Some(e) = cause.downcast_ref::<serde_json::Error>() {
            return format!("JSON 格式错误（第 {} 行，第 {} 列）", e.line(), e.column());
        }
    }
    let sanitize_detail = |raw: &str| -> String {
        raw.split_whitespace()
            .map(|part| {
                if part.contains("http:") || part.contains("https:") || part.contains('=') {
                    "[请求参数已隐藏]"
                } else {
                    part
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(220)
            .collect()
    };
    let text = error.to_string();
    // Script exception text is untrusted and may contain credentials; redact URLs/key=val while
    // keeping actionable failure details so both users and the workbench AI can diagnose root cause.
    if text.contains("Plugin initialization") || text.contains("SyntaxError") {
        let detail = text
            .split_once(':')
            .map(|(_, rest)| sanitize_detail(rest))
            .unwrap_or_default();
        if !detail.is_empty() && detail != "unknown" && detail != "error" {
            return format!("脚本初始化失败：{detail}");
        }
        return "脚本初始化失败：语法错误或宿主接口不兼容".into();
    }
    if text.contains("Plugin call") || text.contains("Plugin job") {
        let detail = text
            .split_once(':')
            .map(|(_, rest)| sanitize_detail(rest))
            .unwrap_or_default();
        if !detail.is_empty() && detail != "unknown" && detail != "error" {
            return format!("脚本执行失败：{detail}");
        }
        return "脚本执行失败：请检查插件参数和网络，或更新插件".into();
    }
    sanitize_detail(&text)
}

#[cfg(test)]
mod package_tests {
    use super::{Kind, diagnostic, engine::tests::fixture};
    #[test]
    fn old_catalog_migrates_and_package_identity_survives() {
        let mut p = fixture("", Kind::Lyrico);
        p.subscription = Some(
            "https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/catalog.json"
                .into(),
        );
        let mut json = serde_json::to_value(&p).unwrap();
        json.as_object_mut().unwrap().remove("package_id");
        json.as_object_mut().unwrap().remove("package_name");
        let mut restored: super::Plugin = serde_json::from_value(json).unwrap();
        assert_eq!(restored.group_name(), "Lyrico Plugins");
        assert_eq!(restored.group_key(), p.group_key());
        restored.package_id = "package-A".into();
        restored.package_name = "Lyrico.zip".into();
        assert_eq!(restored.group_key(), "package-A");
        assert_eq!(restored.group_name(), "Lyrico.zip");
    }
    #[test]
    fn diagnostics_keep_reason_without_request_url() {
        let error = anyhow::anyhow!("HTTP 403 https://example.invalid/?key=secret");
        let reason = diagnostic(&error);
        assert!(reason.contains("403"));
        assert!(!reason.contains("secret"));
        assert!(!reason.contains("example.invalid"));
        let error = serde_json::from_str::<serde_json::Value>("{ bad").unwrap_err();
        assert!(diagnostic(&error.into()).contains("JSON"));
        let call_err = anyhow::anyhow!(
            "Plugin call failed: API key invalid at https://api.example.invalid/?token=abc123"
        );
        let call_reason = diagnostic(&call_err);
        assert!(call_reason.starts_with("脚本执行失败："));
        assert!(call_reason.contains("API key invalid"));
        assert!(!call_reason.contains("abc123"));
        assert!(!call_reason.contains("api.example.invalid"));
        let empty_call = anyhow::anyhow!("Plugin call failed: unknown");
        assert_eq!(
            diagnostic(&empty_call),
            "脚本执行失败：请检查插件参数和网络，或更新插件"
        );
    }
}
