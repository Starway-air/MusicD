//! Static HTTPS marketplace. Parsing and previewing a verified package never
//! commits it. The normal unified import dialog owns the commit and rollback.
use super::{
    ImportPreview, build_import_preview,
    format::{self, PACKAGE_SIZE_LIMIT},
};
use crate::{atomic_file, http, plugins, settings, version, workbench::WorkbenchState};
use anyhow::{Context, Result, ensure};
use reqwest::{Response, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

pub const DEFAULT_INDEX: &str =
    "https://github.com/Starway-air/MusicD/releases/latest/download/plugins-index.json";
const STARTER_INDEX: &[u8] = include_bytes!("../../../../market/plugins-index.json");
const MAX_INDEX_BYTES: usize = 2 * 1024 * 1024;
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
pub struct MarketIndex {
    #[serde(default = "schema")]
    schema_version: u8,
    #[serde(default)]
    pub updated_at: String,
    pub plugins: Vec<MarketPlugin>,
}

fn schema() -> u8 {
    1
}

#[derive(Clone, Debug, Deserialize)]
pub struct MarketPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub min_app_version: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    pub package_url: String,
    pub size: u64,
    pub sha256: String,
    #[serde(skip)]
    search_text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallStatus<'a> {
    New,
    Installed(&'a str),
    Update(&'a str),
    Incompatible(&'a str),
    Subscribed,
}

#[derive(Default)]
pub struct Inventory {
    versions: HashMap<String, (String, bool)>,
}

impl Inventory {
    pub fn current() -> Self {
        // Copy only IDs, versions and ownership, never plugin scripts, action
        // bodies, pending conflicts, or the workbench registry on every frame.
        let installed = plugins::market_versions();
        let mut versions = super::manager::market_versions();
        for (id, package, version, subscribed) in installed {
            let owner = versions
                .entry(package)
                .or_insert_with(|| (version.clone(), subscribed));
            let managed = owner.1 || subscribed;
            versions
                .entry(id)
                .and_modify(|v| v.1 |= managed)
                .or_insert((version, managed));
        }
        Self { versions }
    }
}

impl MarketPlugin {
    pub fn status<'a>(&'a self, installed: &'a Inventory) -> InstallStatus<'a> {
        if let Some(min) = self.min_app_version.as_deref()
            && version::is_newer(min, APP_VERSION)
        {
            return InstallStatus::Incompatible(min);
        }
        match installed.versions.get(&self.id) {
            None => InstallStatus::New,
            Some((_, true)) => InstallStatus::Subscribed,
            Some((v, _)) if version::is_newer(&self.version, v) || !version::is_valid(v) => {
                InstallStatus::Update(v)
            }
            Some((v, _)) => InstallStatus::Installed(v),
        }
    }

    pub fn matches(&self, lower_query: &str, category: Option<&str>) -> bool {
        category.is_none_or(|cat| self.category == cat)
            && lower_query
                .split_whitespace()
                .all(|word| self.search_text.contains(word))
    }
}

pub fn permission_label(name: &str) -> &str {
    match name {
        "network" | "net" => "网络访问",
        "filesystem" | "fs" => "文件访问",
        "read_state" => "读取应用状态",
        "clipboard" => "剪贴板",
        "input" | "keyboard" => "键鼠输入",
        "process" | "exec" => "启动进程",
        "external_app" => "联动外部应用",
        "notifications" => "发送通知",
        "search" => "音乐搜索",
        "musicUrl" => "音频链接",
        "getLyrics" => "歌词",
        "searchCovers" => "封面",
        "searchSongs" => "标签匹配",
        "workflow" => "工作台流程",
        other => other,
    }
}

pub fn https_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).context("市场地址无效")?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && raw.len() <= 4096
            && !raw.chars().any(char::is_control),
        "市场地址须为不含账号、密码或片段的 HTTPS 链接"
    );
    Ok(url)
}

pub(super) fn parse_index(bytes: &[u8]) -> Result<MarketIndex> {
    ensure!(bytes.len() <= MAX_INDEX_BYTES, "市场索引超过 2 MB");
    let mut index: MarketIndex =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .context("市场索引不是有效的 JSON")?;
    ensure!(index.schema_version == 1, "不支持的市场索引版本");
    ensure!(
        index.plugins.len() <= 512 && index.updated_at.len() <= 80,
        "市场索引条目或时间字段超限"
    );
    let mut ids = HashSet::new();
    for item in &mut index.plugins {
        ensure!(
            format::valid_id(&item.id)
                && !item.id.starts_with('.')
                && !item.id.ends_with('.')
                && ids.insert(item.id.clone()),
            "市场插件 ID 无效或重复"
        );
        ensure!(
            !item.name.trim().is_empty()
                && item.name.len() <= 256
                && item.author.len() <= 256
                && item.description.len() <= 4096
                && item.category.chars().count() <= 24
                && item.tags.len() <= 32
                && item.permissions.len() <= 32
                && item
                    .tags
                    .iter()
                    .chain(&item.permissions)
                    .all(|s| s.len() <= 128),
            "市场条目 {} 的说明字段无效或超长",
            item.id
        );
        ensure!(
            item.version.len() <= 80
                && version::is_valid(&item.version)
                && item
                    .min_app_version
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_none_or(|v| v.len() <= 80 && version::is_valid(v)),
            "市场条目 {} 版本无效",
            item.id
        );
        https_url(&item.package_url)?;
        if let Some(home) = item.homepage.as_ref().filter(|s| !s.is_empty()) {
            https_url(home)?;
        }
        ensure!(
            item.sha256.len() == 64 && item.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "市场条目 {} 的 SHA-256 无效",
            item.id
        );
        ensure!(
            (1..=PACKAGE_SIZE_LIMIT as u64).contains(&item.size),
            "市场条目 {} 大小无效，最大 32 MiB",
            item.id
        );
        item.category = item.category.trim().to_owned();
        if item.category.is_empty() {
            item.category = "其他".to_owned();
        }
        item.search_text = [
            &item.name,
            &item.id,
            &item.author,
            &item.description,
            &item.category,
        ]
        .into_iter()
        .chain(&item.tags)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    }
    Ok(index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Snapshot,
    Cache,
    Online,
}

fn cache_path(source: &str) -> PathBuf {
    let key = hex::encode(Sha256::digest(source.as_bytes()));
    settings::settings_path()
        .with_file_name("market")
        .join(format!("{key}.json"))
}

pub fn snapshot(source: &str) -> Option<(MarketIndex, Origin)> {
    snapshot_at(source, cache_path(source))
}

fn snapshot_at(source: &str, path: PathBuf) -> Option<(MarketIndex, Origin)> {
    if std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_INDEX_BYTES as u64)
        && let Ok(bytes) = std::fs::read(&path)
        && let Ok(index) = parse_index(&bytes)
    {
        return Some((index, Origin::Cache));
    }
    if source == DEFAULT_INDEX {
        Some((parse_index(STARTER_INDEX).ok()?, Origin::Snapshot))
    } else {
        None
    }
}

async fn fetch(url: &str, seconds: u64) -> Result<Response> {
    http::https_client()
        .get(https_url(url)?)
        .timeout(Duration::from_secs(seconds))
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("无法连接插件市场")?
        .error_for_status()
        .map_err(reqwest::Error::without_url)
        .context("市场请求失败")
}

async fn bounded_body(
    mut response: Response,
    limit: usize,
    mut report: impl FnMut(u64),
) -> Result<Vec<u8>> {
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= limit as u64),
        "下载大小超出限制"
    );
    let mut data = Vec::new();
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        ensure!(
            bytes.len() <= limit.saturating_sub(data.len()),
            "下载大小超出限制"
        );
        data.extend_from_slice(&bytes);
        report(data.len() as u64);
    }
    Ok(data)
}

pub async fn refresh(source: String) -> Result<(MarketIndex, Option<String>)> {
    let bytes = bounded_body(fetch(&source, 15).await?, MAX_INDEX_BYTES, |_| {}).await?;
    tokio::task::spawn_blocking(move || {
        let index = parse_index(&bytes)?;
        let warning = atomic_file::write_atomic(&cache_path(&source), &bytes)
            .err()
            .map(|e| format!("索引已刷新，本地缓存写入失败：{e}"));
        Ok((index, warning))
    })
    .await?
}

pub(super) fn verify_package(entry: &MarketPlugin, data: &[u8]) -> Result<()> {
    ensure!(
        entry.size == data.len() as u64 && data.len() <= PACKAGE_SIZE_LIMIT,
        "插件包大小与索引不符，已停止安装"
    );
    ensure!(
        hex::encode(Sha256::digest(data)).eq_ignore_ascii_case(&entry.sha256),
        "插件包 SHA-256 校验失败，已停止安装"
    );
    Ok(())
}

pub async fn prepare(
    entry: MarketPlugin,
    state: WorkbenchState,
    report: impl FnMut(u64),
) -> Result<ImportPreview> {
    let before = Inventory::current();
    let initial = entry.status(&before);
    ensure!(
        matches!(initial, InstallStatus::New | InstallStatus::Update(_)),
        "本地状态已变化或版本不兼容，请重新检查"
    );
    let bytes = bounded_body(
        fetch(&entry.package_url, 90).await?,
        entry.size as usize,
        report,
    )
    .await?;
    verify_package(&entry, &bytes)?;
    let parsed = format::parse_market_package(bytes, &entry, &state.revisions()).await?;
    ensure!(
        initial == entry.status(&Inventory::current()),
        "本地状态已变化，请重新检查"
    );
    Ok(build_import_preview(parsed, &plugins::catalog(), &state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn manifest() -> Value {
        serde_json::from_slice(STARTER_INDEX).unwrap()
    }

    #[test]
    fn template_schema_validates_entries_and_filters_by_category_and_words() {
        let mut doc = manifest();
        doc.as_object_mut().unwrap().remove("schema_version");
        let index = parse_index(&serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(index.plugins.len(), 2);
        let source = &index.plugins[0];
        assert!(source.matches("chksz 搜索 lx", Some("音乐来源")));
        assert!(!source.matches("chksz", Some("工作台")));
        assert!(!source.matches("chksz unknown", None));
        assert!(index.plugins[1].matches("归档 musicdesk", None));
        assert!(parse_index(&vec![b' '; MAX_INDEX_BYTES + 1]).is_err());
        doc["schema_version"] = json!(2);
        assert!(parse_index(&serde_json::to_vec(&doc).unwrap()).is_err());
        doc["schema_version"] = json!(1);
        doc["plugins"][1] = doc["plugins"][0].clone();
        assert!(parse_index(&serde_json::to_vec(&doc).unwrap()).is_err());
        for (field, value) in [
            ("id", json!("../source")),
            ("name", json!("  ")),
            ("package_url", json!("http://example.org/a.zip")),
            ("homepage", json!("https://user:secret@example.org/")),
            ("sha256", json!("x".repeat(64))),
            ("version", json!("unknown")),
            ("min_app_version", json!("broken")),
            ("size", json!(0)),
            ("size", json!(PACKAGE_SIZE_LIMIT + 1)),
        ] {
            let mut bad = manifest();
            bad["plugins"][0][field] = value;
            assert!(
                parse_index(&serde_json::to_vec(&bad).unwrap()).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn respects_subscriptions_local_versions_and_minimum_app_version() {
        let mut item = parse_index(STARTER_INDEX).unwrap().plugins.remove(0);
        let mut inventory = Inventory::default();
        assert_eq!(item.status(&inventory), InstallStatus::New);
        for (v, subscribed, expected) in [
            ("0.9", false, InstallStatus::Update("0.9")),
            ("1.0.0", false, InstallStatus::Installed("1.0.0")),
            ("2.0", false, InstallStatus::Installed("2.0")),
            ("0.9", true, InstallStatus::Subscribed),
        ] {
            inventory
                .versions
                .insert(item.id.clone(), (v.into(), subscribed));
            assert_eq!(item.status(&inventory), expected);
        }
        item.min_app_version = Some("999.0".into());
        assert_eq!(
            item.status(&inventory),
            InstallStatus::Incompatible("999.0")
        );
    }

    #[test]
    fn isolates_cache_by_source_and_ignores_corruption_without_cross_source_fallback() {
        let other = "https://example.org/v2/index.json";
        assert_ne!(cache_path(other), cache_path(DEFAULT_INDEX));
        let path = std::env::temp_dir().join(format!(
            "musicdesk-market-cache-{}.json",
            std::process::id()
        ));
        atomic_file::write_atomic(&path, STARTER_INDEX).unwrap();
        assert_eq!(snapshot_at(other, path.clone()).unwrap().1, Origin::Cache);
        atomic_file::write_atomic(&path, b"bad json").unwrap();
        assert!(snapshot_at(other, path.clone()).is_none());
        assert_eq!(
            snapshot_at(DEFAULT_INDEX, path.clone()).unwrap().1,
            Origin::Snapshot
        );
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    #[ignore = "requires access to the pinned public GitHub assets"]
    async fn published_market_files_match_the_bundled_index() {
        for entry in parse_index(STARTER_INDEX).unwrap().plugins {
            let mut received = 0;
            let response = fetch(&entry.package_url, 60).await.unwrap();
            let data = bounded_body(response, entry.size as usize, |n| received = n)
                .await
                .unwrap();
            verify_package(&entry, &data).unwrap();
            assert_eq!(received, entry.size);
            println!("verified {} {} ({received} bytes)", entry.id, entry.version);
        }
    }

    #[test]
    fn corruption_and_size_mismatch_stop_before_import() {
        let mut entry = parse_index(STARTER_INDEX).unwrap().plugins.remove(0);
        entry.size = 3;
        entry.sha256 = hex::encode_upper(Sha256::digest(b"abc"));
        verify_package(&entry, b"abc").unwrap();
        assert!(verify_package(&entry, b"abd").is_err());
        assert!(verify_package(&entry, b"abcd").is_err());
    }

    #[tokio::test]
    async fn rejects_unpinned_payloads_and_mismatched_ids_or_versions() {
        let mut entry = parse_index(STARTER_INDEX).unwrap().plugins.remove(0);
        let nested = json!({
            "format": "musicdesk-package", "schema_version": 1,
            "package": {"id":entry.id,"name":"test","version":entry.version},
            "plugins":[{"url":"https://example.invalid/unpinned.js"}]
        });
        let err = format::parse_market_package(serde_json::to_vec(&nested).unwrap(), &entry, &[])
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("自包含"), "{err:#}");
        let script = include_bytes!("../../../../plugins/chksz-music-source.js");
        entry.version = "9.0".into();
        assert!(
            format::parse_market_package(script.to_vec(), &entry, &[])
                .await
                .is_err()
        );
        entry.version = "1.0.0".into();
        entry.id = "lx.unrelated".into();
        assert!(
            format::parse_market_package(script.to_vec(), &entry, &[])
                .await
                .is_err()
        );
    }
}
