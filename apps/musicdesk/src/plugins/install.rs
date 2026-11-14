use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};
const LIMIT: usize = 16 * 1024 * 1024;
pub async fn import(input: String) -> Result<usize> {
    import_with_policy(input, false).await
}

pub async fn import_confirmed(input: String) -> Result<usize> {
    import_with_policy(input, true).await
}

async fn import_with_policy(input: String, allow_downgrade: bool) -> Result<usize> {
    let input = input.trim().to_string();
    if input.is_empty() {
        bail!("请选择文件或输入订阅地址 / 脚本内容")
    }
    let package_name = if input.starts_with("http://") || input.starts_with("https://") {
        if input.contains("Replica0110/Lyrico-Plugins") {
            "Lyrico Plugins".into()
        } else {
            reqwest::Url::parse(&input)
                .ok()
                .and_then(|u| u.path_segments()?.next_back().map(str::to_owned))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "网络订阅".into())
        }
    } else if !input.contains('\n') && std::path::Path::new(&input).is_file() {
        std::path::Path::new(&input)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        "剪贴板脚本".into()
    };
    let package_id = hex::encode(Sha256::digest(if input.contains('\n') {
        package_name.as_bytes()
    } else {
        input.as_bytes()
    }));
    let mut plugins = if input.starts_with("https://") || input.starts_with("http://") {
        fetch(&normalize_url(&input), 0).await?
    } else if std::path::Path::new(&input).is_file() {
        let path = std::path::PathBuf::from(&input);
        let size = tokio::fs::metadata(&path).await?.len();
        if size > LIMIT as u64 {
            bail!("插件包超过 16 MB")
        };
        let data = tokio::fs::read(path).await?;
        parse(data, None).await?
    } else {
        parse(input.clone().into_bytes(), None).await?
    };
    if plugins.is_empty() {
        bail!("没有找到支持的 LX 脚本或 Lyrico 插件")
    };
    for p in &mut plugins {
        p.package_id = package_id.clone();
        p.package_name = package_name.clone();
        validate(p).await?;
    }
    if !allow_downgrade {
        let installed = super::catalog();
        let downgrades = plugins
            .iter()
            .filter_map(|incoming| {
                let current = installed.plugins.iter().find(|p| p.id == incoming.id)?;
                (compare_versions(&incoming.version, &current.version)
                    == Some(std::cmp::Ordering::Less))
                .then(|| {
                    format!(
                        "{} {} → {}",
                        incoming.name, current.version, incoming.version
                    )
                })
            })
            .collect::<Vec<_>>();
        if !downgrades.is_empty() {
            bail!("VERSION_DOWNGRADE:{}", downgrades.join("；"));
        }
    }
    let count = plugins.len();
    change(|catalog| {
        for mut p in plugins {
            if let Some(old) = catalog.plugins.iter_mut().find(|old| old.id == p.id) {
                p.enabled = old.enabled;
                p.config = old.config.clone();
                p.disabled_capabilities = old.disabled_capabilities.clone();
                p.auto_update = old.auto_update;
                p.interval_hours = old.interval_hours;
                *old = p;
            } else {
                catalog.plugins.push(p)
            }
        }
    })?;
    Ok(count)
}

fn compare_versions(incoming: &str, installed: &str) -> Option<std::cmp::Ordering> {
    fn parts(value: &str) -> Option<Vec<u64>> {
        value
            .trim()
            .trim_start_matches(['v', 'V'])
            .split(['.', '-', '+'])
            .take_while(|part| !part.is_empty())
            .map(|part| part.parse().ok())
            .collect()
    }
    let mut incoming = parts(incoming)?;
    let mut installed = parts(installed)?;
    let length = incoming.len().max(installed.len());
    incoming.resize(length, 0);
    installed.resize(length, 0);
    Some(incoming.cmp(&installed))
}
fn normalize_url(url: &str) -> String {
    if url.trim_end_matches('/') == "https://github.com/Replica0110/Lyrico-Plugins" {
        "https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/catalog.json".into()
    } else {
        url.into()
    }
}
async fn download(url: &str) -> Result<Vec<u8>> {
    let url = reqwest::Url::parse(url)?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持 HTTP(S) 来源")
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()?;
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if data.len() + chunk.len() > LIMIT {
            bail!("插件包超过 16 MB")
        };
        data.extend_from_slice(&chunk)
    }
    Ok(data)
}
fn fetch(
    url: &str,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<Plugin>>> + Send + '_>> {
    Box::pin(async move {
        if depth > 1 {
            bail!("订阅目录嵌套过深")
        };
        let data = match download(url).await {
            Ok(data) => data,
            Err(error)
                if url
                    == "https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/catalog.json"
                    && error
                        .downcast_ref::<reqwest::Error>()
                        .and_then(|e| e.status())
                        == Some(reqwest::StatusCode::NOT_FOUND) =>
            {
                // Upstream documentation advertises catalog.json before its first release.
                // The published aggregate ZIP is an equivalent subscription fallback.
                download("https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/Lyrico-Plugins.zip").await?
            }
            Err(error) => return Err(error),
        };
        if let Ok(value) = serde_json::from_slice::<Value>(&data)
            && let Some(entries) = value["plugins"].as_array()
        {
            if entries.len() > 32 {
                bail!("订阅目录最多 32 项")
            };
            let mut all = Vec::new();
            for item in entries {
                let link = if let Some(link) = item["downloadUrl"].as_str() {
                    reqwest::Url::parse(link)?
                } else {
                    let asset = item["asset"].as_str().context("订阅缺少下载地址")?;
                    safe_relative(asset)?;
                    reqwest::Url::parse(url)?.join(asset)?
                };
                let bytes = download(link.as_str()).await?;
                if let Some(hash) = item["sha256"].as_str()
                    && !hex::encode(Sha256::digest(&bytes)).eq_ignore_ascii_case(hash)
                {
                    bail!("插件校验失败，已保留旧版")
                }
                let mut plugins = parse(bytes, Some(url.to_string())).await?;
                for p in &plugins {
                    if item["id"].as_str() != Some(&p.id) {
                        bail!("目录与插件身份不一致")
                    }
                }
                all.append(&mut plugins);
            }
            Ok(all)
        } else {
            parse(data, Some(url.to_string())).await
        }
    })
}
async fn parse(data: Vec<u8>, subscription: Option<String>) -> Result<Vec<Plugin>> {
    if data.starts_with(b"PK") {
        let bundles = tokio::task::spawn_blocking(move || unpack(data)).await??;
        let mut out = Vec::new();
        for (manifest, script) in bundles {
            out.push(make(Kind::Lyrico, manifest, script, subscription.clone())?)
        }
        Ok(out)
    } else {
        let script = String::from_utf8(data)?;
        if !script.contains("lx") && !script.lines().take(30).any(|l| l.contains("@name")) {
            bail!("裸脚本仅支持 LX 格式；Lyrico 请导入 ZIP 包")
        };
        let header = |key: &str| {
            script.lines().take(30).find_map(|l| {
                l.trim()
                    .trim_start_matches('*')
                    .trim()
                    .strip_prefix(key)
                    .map(|v| v.trim().to_string())
            })
        };
        let name = header("@name").unwrap_or_else(|| "LX 来源".into());
        let version = header("@version").unwrap_or_else(|| "未知".into());
        let identity = subscription.as_deref().unwrap_or(&name);
        let id = format!(
            "lx.{}",
            &hex::encode(Sha256::digest(identity.as_bytes()))[..24]
        );
        Ok(vec![make(
            Kind::Lx,
            json!({"id":id,"name":name,"versionName":version,"author":header("@author"),"description":header("@description"),"homepage":header("@homepage")}),
            script,
            subscription,
        )?])
    }
}
fn unpack(data: Vec<u8>) -> Result<Vec<(Value, String)>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    if zip.len() > 512 {
        bail!("插件包文件过多")
    };
    let mut files = BTreeMap::new();
    let mut total = 0usize;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        if file.is_dir() {
            continue;
        };
        let path = file.enclosed_name().context("插件路径越界")?;
        let name = path.to_string_lossy().replace('\\', "/");
        if file.size() > LIMIT as u64 {
            bail!("插件文件过大")
        };
        let mut b = Vec::new();
        file.by_ref().take(LIMIT as u64 + 1).read_to_end(&mut b)?;
        total += b.len();
        if total > LIMIT {
            bail!("解压大小超过 16 MB")
        };
        files.insert(name, b);
    }
    let mut out = Vec::new();
    for (name, data) in &files {
        if name.rsplit('/').next() != Some("manifest.json") {
            continue;
        };
        let mut manifest: Value = serde_json::from_slice(data)?;
        let prefix = name.strip_suffix("manifest.json").unwrap();
        let mut script = String::new();
        if let Some(dirs) = manifest["includeDirs"].as_array() {
            for dir in dirs {
                let dir = dir.as_str().context("includeDirs")?;
                safe_relative(dir)?;
                let include = format!("{prefix}{}/", dir.trim_end_matches('/'));
                for (name, data) in files
                    .iter()
                    .filter(|(name, _)| name.starts_with(&include) && name.ends_with(".js"))
                {
                    script.push_str(&format!("\n// {name}\n"));
                    script.push_str(std::str::from_utf8(data)?);
                    script.push('\n');
                }
            }
        }
        let entry = manifest["entry"].as_str().unwrap_or("source.js");
        safe_relative(entry)?;
        script.push_str(std::str::from_utf8(
            files
                .get(&format!("{prefix}{entry}"))
                .context("插件入口不存在")?,
        )?);
        let locale = manifest["i18n"]["resources"]["zh-Hans"]
            .as_str()
            .or_else(|| manifest["i18n"]["resources"]["en"].as_str());
        let strings = locale
            .and_then(|l| files.get(&format!("{prefix}{l}")))
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .unwrap_or(json!({}));
        if let Some(key) = manifest["name"].as_str().and_then(|n| n.strip_prefix('@')) {
            manifest["name"] = strings[key].clone()
        };
        manifest["strings"] = strings;
        out.push((manifest, script));
    }
    Ok(out)
}
fn safe_relative(path: &str) -> Result<()> {
    if path.is_empty()
        || path.contains('\\')
        || path.contains(':')
        || path.starts_with('/')
        || path.split('/').any(|p| p == ".." || p == ".")
    {
        bail!("插件路径不合法")
    };
    Ok(())
}
fn make(
    kind: Kind,
    manifest: Value,
    script: String,
    subscription: Option<String>,
) -> Result<Plugin> {
    let id = manifest["id"].as_str().context("插件缺少 id")?.to_string();
    if id.len() > 160
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
    {
        bail!("插件 ID 不合法")
    };
    if kind == Kind::Lyrico
        && (manifest["apiVersion"].as_u64().unwrap_or(1) > 5
            || manifest["minHostApiVersion"].as_u64().unwrap_or(1) > 4)
    {
        bail!("插件需要更高版本的宿主协议")
    }
    let mut config = json!({});
    if let Some(fields) = manifest["configFields"].as_array() {
        for field in fields {
            if let Some(key) = field["key"].as_str() {
                config[key] = field["defaultValue"].clone()
            }
        }
    }
    Ok(Plugin {
        package_id: String::new(),
        package_name: String::new(),
        id,
        name: manifest["name"].as_str().unwrap_or("Lyrico 来源").into(),
        version: manifest["versionName"].as_str().unwrap_or("1").into(),
        kind,
        enabled: true,
        capabilities: manifest["capabilities"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        disabled_capabilities: Vec::new(),
        sources: json!({}),
        config,
        manifest,
        script,
        auto_update: subscription.is_some(),
        subscription,
        interval_hours: 24,
        checked_at: now(),
        updated_at: now(),
        last_error: None,
    })
}
async fn validate(plugin: &mut Plugin) -> Result<()> {
    invoke(plugin.clone(), "syntax", json!({})).await?;
    let result = match invoke(plugin.clone(), "inspect", json!({})).await {
        Ok(value) => value,
        Err(error) if plugin.kind == Kind::Lx => {
            plugin.capabilities = vec!["musicUrl".into()];
            plugin.last_error = Some(super::diagnostic(&error));
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    if plugin.kind == Kind::Lx {
        plugin.sources = result["sources"].clone();
        if !plugin.sources.is_object() {
            bail!("LX 脚本未声明来源")
        };
        plugin.capabilities = vec!["musicUrl".into()];
        if !plugin.sources.as_object().unwrap().values().any(|s| {
            s["actions"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == "musicUrl"))
        }) {
            bail!("LX 脚本不支持 musicUrl")
        }
    } else if !plugin
        .capabilities
        .iter()
        .any(|c| ["searchSongs", "getLyrics", "searchCovers"].contains(&c.as_str()))
    {
        bail!("插件没有支持的能力")
    };
    Ok(())
}
pub async fn update_due(force: bool) -> Result<usize> {
    let ids = catalog()
        .plugins
        .into_iter()
        .filter(|p| {
            p.subscription.is_some()
                && (force
                    || (p.auto_update
                        && now().saturating_sub(p.checked_at)
                            >= p.interval_hours.clamp(1, 8760) * 3600))
        })
        .map(|p| p.id)
        .collect();
    update_selected(ids).await
}
pub async fn update_selected(ids: Vec<String>) -> Result<usize> {
    let snapshot = catalog();
    let mut urls = Vec::new();
    for p in &snapshot.plugins {
        if ids.contains(&p.id)
            && let Some(url) = &p.subscription
            && !urls.contains(url)
        {
            urls.push(url.clone());
        }
    }
    let mut updated = 0;
    for url in urls {
        let result = async {
            let mut plugins = fetch(&url, 0).await?;
            plugins.retain(|p| ids.contains(&p.id));
            for p in &mut plugins {
                validate(p).await?;
                if let Some(error) = &p.last_error {
                    bail!("{error}");
                }
            }
            Ok::<_, anyhow::Error>(plugins)
        }
        .await;
        let error = result.as_ref().err().map(super::diagnostic);
        let returned = result
            .as_ref()
            .ok()
            .map(|rows| {
                rows.iter()
                    .map(|p| p.id.clone())
                    .collect::<std::collections::HashSet<_>>()
            })
            .unwrap_or_default();
        change(|catalog| {
            updated += apply_selected_update(catalog, &url, &ids, result.ok());
            for p in &mut catalog.plugins {
                if ids.contains(&p.id) && p.subscription.as_deref() == Some(&url) {
                    if let Some(error) = &error {
                        p.last_error = Some(error.clone());
                    } else if !returned.contains(&p.id) {
                        p.last_error = Some("订阅目录中已找不到此插件，保留已安装版本".into());
                        p.checked_at = now();
                    }
                }
            }
        })?;
    }
    Ok(updated)
}
fn apply_subscription_update(
    catalog: &mut Catalog,
    url: &str,
    result: Option<Vec<Plugin>>,
) -> usize {
    let mut updated = 0;
    if let Some(plugins) = result {
        for mut p in plugins {
            if let Some(old) = catalog
                .plugins
                .iter_mut()
                .find(|old| old.id == p.id && old.subscription.as_deref() == Some(url))
            {
                let changed = old.script != p.script;
                updated += usize::from(changed);
                p.enabled = old.enabled;
                p.config = old.config.clone();
                p.auto_update = old.auto_update;
                p.interval_hours = old.interval_hours;
                p.disabled_capabilities = old.disabled_capabilities.clone();
                p.package_id = old.package_id.clone();
                p.package_name = old.package_name.clone();
                if !changed {
                    p.updated_at = old.updated_at;
                }
                *old = p;
            }
        }
    } else {
        for p in &mut catalog.plugins {
            if p.subscription.as_deref() == Some(url) {
                p.checked_at = now();
                p.last_error = Some("更新失败，继续使用已安装版本".into());
            }
        }
    }
    updated
}
#[cfg(test)]
mod tests {
    use super::{apply_subscription_update, safe_relative, unpack};
    use crate::plugins::{Catalog, Kind, engine::tests::fixture};
    #[test]
    fn subscription_failure_preserves_code_and_update_preserves_preferences() {
        let url = "https://example.invalid/source.js";
        let mut p = fixture("old", Kind::Lx);
        p.subscription = Some(url.into());
        p.enabled = false;
        p.disabled_capabilities = vec!["musicUrl".into()];
        p.interval_hours = 72;
        let mut catalog = Catalog {
            version: 1,
            plugins: vec![p],
            ..Default::default()
        };
        assert_eq!(apply_subscription_update(&mut catalog, url, None), 0);
        assert_eq!(catalog.plugins[0].script, "old");
        let mut next = fixture("new", Kind::Lx);
        next.subscription = Some(url.into());
        assert_eq!(
            apply_subscription_update(&mut catalog, url, Some(vec![next])),
            1
        );
        assert_eq!(catalog.plugins[0].script, "new");
        assert!(!catalog.plugins[0].enabled);
        assert_eq!(catalog.plugins[0].interval_hours, 72);
        assert_eq!(catalog.plugins[0].disabled_capabilities, ["musicUrl"]);
        // An in-flight update cannot revive a removed or resubscribed source.
        assert_eq!(
            apply_subscription_update(
                &mut catalog,
                "https://other.invalid",
                Some(vec![fixture("wrong", Kind::Lx)])
            ),
            0
        );
        assert_eq!(catalog.plugins[0].script, "new");
    }
    #[test]
    fn reject_unsafe_paths() {
        for p in ["../source.js", "C:/source.js", "/x", "lib/../../x", "a\\b"] {
            assert!(safe_relative(p).is_err())
        }
        assert!(safe_relative("lib/api.js").is_ok());
        assert!(unpack(vec![1, 2, 3]).is_err())
    }
}

fn apply_selected_update(
    catalog: &mut Catalog,
    url: &str,
    ids: &[String],
    result: Option<Vec<Plugin>>,
) -> usize {
    let mut selected = Catalog {
        plugins: catalog
            .plugins
            .iter()
            .filter(|p| ids.contains(&p.id))
            .cloned()
            .collect(),
        ..Default::default()
    };
    let updated = apply_subscription_update(
        &mut selected,
        url,
        result.map(|plugins| {
            plugins
                .into_iter()
                .filter(|p| ids.contains(&p.id))
                .collect()
        }),
    );
    for p in selected.plugins {
        if let Some(old) = catalog.plugins.iter_mut().find(|old| old.id == p.id) {
            *old = p;
        }
    }
    updated
}
#[cfg(test)]
mod selected_update_tests {
    use super::{Catalog, Kind, apply_selected_update};
    use crate::plugins::engine::tests::fixture;
    #[test]
    fn shared_subscription_only_replaces_requested_plugin_and_keeps_policies() {
        let url = "https://example.invalid/catalog.json";
        let mut a = fixture("old-a", Kind::Lyrico);
        a.id = "a".into();
        a.subscription = Some(url.into());
        a.disabled_capabilities = vec!["getLyrics".into()];
        let mut b = fixture("old-b", Kind::Lyrico);
        b.id = "b".into();
        b.subscription = Some(url.into());
        b.auto_update = false;
        let mut next_a = a.clone();
        next_a.script = "new-a".into();
        next_a.disabled_capabilities.clear();
        let mut next_b = b.clone();
        next_b.script = "new-b".into();
        let mut c = Catalog {
            plugins: vec![a, b],
            ..Default::default()
        };
        assert_eq!(
            apply_selected_update(&mut c, url, &["a".into()], Some(vec![next_a, next_b])),
            1
        );
        assert_eq!(c.plugins[0].script, "new-a");
        assert_eq!(c.plugins[0].disabled_capabilities, ["getLyrics"]);
        assert_eq!(c.plugins[1].script, "old-b");
        assert!(!c.plugins[1].auto_update);
        apply_selected_update(&mut c, url, &["a".into()], None);
        assert!(c.plugins[0].last_error.is_some());
        assert!(c.plugins[1].last_error.is_none());
    }
}
