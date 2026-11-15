//! User-installed JavaScript sources. No filesystem/process APIs are exposed to scripts.
pub(crate) mod bridge;
mod engine;
mod install;
pub(crate) mod ui;
use anyhow::{Context, Result, bail};
pub use install::{import, import_confirmed, update_due, update_selected};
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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    pub enabled: bool,
    pub capabilities: Vec<String>,
    pub disabled_capabilities: Vec<String>,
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
impl Plugin {
    pub fn group_key(&self) -> String {
        if !self.package_id.is_empty() {
            return self.package_id.clone();
        }
        self.subscription
            .clone()
            .unwrap_or_else(|| match self.kind {
                Kind::Lx => "legacy-lx".into(),
                Kind::Lyrico => "legacy-lyrico".into(),
            })
    }
    pub fn group_name(&self) -> String {
        if !self.package_name.is_empty() {
            return self.package_name.clone();
        }
        if let Some(url) = &self.subscription {
            if url.contains("Replica0110/Lyrico-Plugins") {
                return "Lyrico Plugins".into();
            }
            return reqwest::Url::parse(url)
                .ok()
                .and_then(|u| u.path_segments()?.next_back().map(str::to_owned))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "网络订阅".into());
        }
        match self.kind {
            Kind::Lx => "LX · 历史导入".into(),
            Kind::Lyrico => "Lyrico · 历史导入".into(),
        }
    }
    pub fn toggle_source(&mut self, capability: &str) {
        if !self.enabled || self.disabled_capabilities.iter().any(|c| c == capability) {
            self.enabled = true;
            self.disabled_capabilities.retain(|c| c != capability);
        } else {
            self.disabled_capabilities.push(capability.into());
        }
    }
    pub fn supports(&self, capability: &str) -> bool {
        self.enabled
            && self.capabilities.iter().any(|c| c == capability)
            && !self.disabled_capabilities.iter().any(|c| c == capability)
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
#[cfg(debug_assertions)]
pub(crate) fn seed_test_plugin(plugin: Plugin) {
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    if !state.plugins.iter().any(|item| item.id == plugin.id) {
        state.plugins.push(plugin);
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
pub fn catalog() -> Catalog {
    store().lock().unwrap_or_else(|e| e.into_inner()).clone()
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
                version: p.version.clone(),
                kind: p.kind.clone(),
                enabled: p.enabled,
                capabilities: p.capabilities.clone(),
                disabled_capabilities: p.disabled_capabilities.clone(),
                sources: p.sources.clone(),
                config: p.config.clone(),
                manifest: p.manifest.clone(),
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
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    let mut next = state.clone();
    f(&mut next);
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
pub fn download_available() -> bool {
    has("musicUrl")
}
#[derive(Serialize, Deserialize)]
pub struct Request {
    pub plugin: Plugin,
    pub method: String,
    pub argument: Value,
}
#[derive(Serialize, Deserialize)]
pub struct Response {
    pub value: Option<Value>,
    pub error: Option<String>,
}
pub fn host_main() -> Result<()> {
    use std::io::{Read, Write};
    let mut data = Vec::new();
    std::io::stdin()
        .take(20 * 1024 * 1024)
        .read_to_end(&mut data)?;
    let request: Request = serde_json::from_slice(&data)?;
    let result = engine::execute(request);
    let response = match result {
        Ok(value) => Response {
            value: Some(value),
            error: None,
        },
        Err(error) => Response {
            value: None,
            error: Some(diagnostic(&error)),
        },
    };
    std::io::stdout().write_all(&serde_json::to_vec(&response)?)?;
    Ok(())
}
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
    let mut child = command.spawn()?;
    let input = serde_json::to_vec(&Request {
        plugin,
        method: method.into(),
        argument,
    })?;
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
    response
        .value
        .context(response.error.unwrap_or_else(|| "插件无返回值".into()))
}
pub async fn invoke(plugin: Plugin, method: &str, mut argument: Value) -> Result<Value> {
    if argument.get("config").is_some() {
        argument["config"] = config_for(&plugin);
    }
    static LIMIT: OnceLock<std::sync::Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let permit = LIMIT
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(4)))
        .clone()
        .acquire_owned()
        .await?;
    let method = method.to_string();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        invoke_sync(plugin, &method, argument)
    })
    .await?
}
pub use bridge::{
    best_lyrics_ranked, is_plugin, metadata, resolve, search_downloads, search_tags,
    selected_lyrics,
};

pub(super) fn credential_entry(id: &str) -> keyring::Result<keyring::Entry> {
    #[cfg(debug_assertions)]
    if let Some(directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR") {
        use sha2::{Digest, Sha256};
        let scope = hex::encode(Sha256::digest(directory.to_string_lossy().as_bytes()));
        return keyring::Entry::new("MusicDesk.Plugins.Test", &format!("{}:{id}", &scope[..16]));
    }
    keyring::Entry::new("MusicDesk.Plugins", id)
}
pub fn config_for(plugin: &Plugin) -> Value {
    let mut config = plugin.config.clone();
    if let Some(saved) = credential_entry(&plugin.id)
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        && let Some(values) = config.as_object_mut()
    {
        values.extend(saved);
    }
    config
}

pub fn source_label(song: &crate::domain::Song) -> String {
    if !is_plugin(song) {
        return song.source_name.into();
    }
    let data = serde_json::from_str::<Value>(&song.id).unwrap_or_default();
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .find(|p| p.id == data["plugin"])
        .map(|p| format!("{} · {}", p.name, song.source_name))
        .unwrap_or_else(|| song.source_name.into())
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
    available.extend(
        catalog
            .plugins
            .iter()
            .filter(|p| p.capabilities.iter().any(|c| c == cap))
            .map(|p| p.id.clone()),
    );
    let mut order = Vec::new();
    for key in catalog
        .source_orders
        .get(cap)
        .into_iter()
        .flatten()
        .chain(available.iter())
    {
        if available.contains(key) && !order.contains(key) {
            order.push(key.clone());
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
    if is_plugin(song) {
        serde_json::from_str::<Value>(&song.id)
            .ok()
            .and_then(|v| v["plugin"].as_str().map(str::to_owned))
            .unwrap_or_default()
    } else {
        crate::tag_sources::PLATFORMS
            .iter()
            .position(|p| {
                *p == if song.provider_id == "chksz" {
                    "chksz"
                } else {
                    song.platform
                }
            })
            .map(builtin_key)
            .unwrap_or_default()
    }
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
    use super::{Catalog, ordered_sources};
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
    let text = error.to_string();
    // Script exception text is untrusted and may contain credentials; classify it.
    if text.contains("Plugin initialization") || text.contains("SyntaxError") {
        return "脚本初始化失败：语法错误或宿主接口不兼容".into();
    }
    if text.contains("Plugin call") || text.contains("Plugin job") {
        return "脚本执行失败：请检查插件参数和网络，或更新插件".into();
    }
    text.split_whitespace()
        .map(|part| {
            if part.contains("http:") || part.contains("https:") || part.contains("=") {
                "[请求参数已隐藏]"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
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
    }
}
