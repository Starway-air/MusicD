use crate::plugins::{self, Kind, Plugin, install};
use crate::workbench::{
    self, ActionBatchBundle, ActionImplementation, CustomAction, Workflow, WorkflowBundle,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read, Write},
    path::Path,
    pin::Pin,
};
use tokio::io::AsyncReadExt;

pub const MDPKG_FORMAT: &str = "musicdesk-package";
pub const MDPKG_SCHEMA_VERSION: u32 = 1;
pub const PACKAGE_SIZE_LIMIT: usize = 32 * 1024 * 1024;
pub const PACKAGE_MAX_FILES: usize = 512;
pub const PACKAGE_MAX_NESTING: usize = 2;
const MANIFEST: &str = "musicdesk-package.json";
const ACTION_DEFINITION: &str = "// @musicdesk-action-definition ";
const FLATTENED: &str = "_musicdesk_flattened";
const LYRICO_CATALOG: &str =
    "https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/catalog.json";
const LYRICO_ZIP: &str =
    "https://github.com/Replica0110/Lyrico-Plugins/releases/latest/download/Lyrico-Plugins.zip";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageSourceKind {
    #[default]
    MusicDeskPackage,
    MixedZip,
    LxScript,
    LyricoBundle,
    FoliumSource,
    LegacyAction,
    LegacyWorkflow,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub update_url: Option<String>,
}

impl Default for PackageMeta {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            version: "1.0.0".into(),
            author: String::new(),
            description: String::new(),
            homepage: String::new(),
            update_url: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackageManifest {
    pub format: String,
    pub schema_version: u32,
    pub package: PackageMeta,
    #[serde(default)]
    pub plugins: Vec<ManifestPluginEntry>,
    #[serde(default)]
    pub actions: Vec<ManifestActionEntry>,
    #[serde(default)]
    pub workflows: Vec<ManifestWorkflowEntry>,
}

macro_rules! manifest_entry {
    ($name:ident { $($field:ident: $ty:ty),* }) => {
        #[derive(Clone, Debug, Default, Serialize, Deserialize)]
        pub struct $name {
            #[serde(skip_serializing_if = "Option::is_none")]
            pub id: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub path: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub url: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub sha256: Option<String>,
            $(#[serde(skip_serializing_if = "Option::is_none")]
            pub $field: Option<$ty>,)*
        }
    };
}

manifest_entry!(ManifestPluginEntry { script: String });
manifest_entry!(ManifestActionEntry {
    source: String,
    action: CustomAction
});
manifest_entry!(ManifestWorkflowEntry {
    workflow: Workflow,
    bundle: WorkflowBundle
});

#[derive(Clone, Debug)]
pub struct ParsedPackage {
    pub package_id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub source_kind: PackageSourceKind,
    pub subscription_url: Option<String>,
    pub plugins: Vec<Plugin>,
    pub actions: Vec<CustomAction>,
    pub workflows: Vec<Workflow>,
    pub notes: Vec<String>,
    pub(crate) restore: Option<super::backup::RestoreGroup>,
}

pub(super) type Files = BTreeMap<String, Vec<u8>>;
type ScanFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

#[derive(Default)]
pub(super) struct Scan {
    pub(super) expanded: usize,
    lyrico_script_bytes: usize,
    pub(super) files: usize,
    kind: PackageSourceKind,
    meta: Option<PackageMeta>,
    plugins: Vec<Plugin>,
    pub(super) actions: Vec<CustomAction>,
    pub(super) workflows: Vec<Workflow>,
    notes: Vec<String>,
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn check_hash(bytes: &[u8], expected: Option<&str>) -> Result<()> {
    ensure!(
        expected.is_none_or(|hash| hash.eq_ignore_ascii_case(&digest(bytes))),
        "扩展资产 SHA-256 校验失败"
    );
    Ok(())
}

pub(super) fn valid_id(id: &str) -> bool {
    (1..=160).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
}

fn safe_path(path: &str) -> Result<()> {
    install::safe_relative_pub(path)?;
    ensure!(
        !path.contains('\0') && path.split('/').all(|part| !part.is_empty()),
        "扩展包路径不合法：{path}"
    );
    Ok(())
}

fn web_url(input: &str, base: Option<&Url>) -> Result<Url> {
    let mut url = match base {
        Some(base) => base.join(input)?,
        None => Url::parse(input)?,
    };
    install::validate_download_url(&url)?;
    url.set_fragment(None);
    Ok(url)
}

pub async fn parse_input(
    input: String,
    installed_actions: &[CustomAction],
) -> Result<ParsedPackage> {
    parse_input_with_options(input, installed_actions, true).await
}

pub(super) async fn parse_input_with_options(
    input: String,
    installed_actions: &[CustomAction],
    validate_plugins: bool,
) -> Result<ParsedPackage> {
    let input = input.trim().trim_start_matches('\u{feff}').trim();
    ensure!(!input.is_empty(), "请选择文件或输入订阅地址 / 扩展内容");
    if !input.contains(['\n', '\r']) && Url::parse(input).is_ok() && !is_drive_path(input) {
        let url = web_url(&install::normalize_url_pub(input), None)?;
        let hint = if url.as_str() == LYRICO_CATALOG {
            "Lyrico Plugins"
        } else {
            url.path_segments()
                .and_then(Iterator::last)
                .filter(|name| !name.is_empty())
                .unwrap_or("网络订阅")
        };
        let mut origin = url.clone();
        let data = match install::download_bytes(url.as_str(), PACKAGE_SIZE_LIMIT).await {
            Err(error)
                if url.as_str() == LYRICO_CATALOG
                    && error
                        .downcast_ref::<reqwest::Error>()
                        .and_then(reqwest::Error::status)
                        == Some(reqwest::StatusCode::NOT_FOUND) =>
            {
                origin = web_url(LYRICO_ZIP, None)?;
                install::download_bytes(origin.as_str(), PACKAGE_SIZE_LIMIT).await?
            }
            result => result?,
        };
        let mut parsed = parse_document(
            data,
            hint,
            Some(origin),
            installed_actions,
            validate_plugins,
        )
        .await?;
        if url.as_str() != parsed.subscription_url.as_deref().unwrap_or_default()
            && parsed.subscription_url.as_deref() == Some(LYRICO_ZIP)
            && url.as_str() == LYRICO_CATALOG
        {
            parsed.package_id = digest(url.as_str().as_bytes());
            parsed.subscription_url = Some(url.to_string());
            for plugin in &mut parsed.plugins {
                plugin.package_id.clone_from(&parsed.package_id);
                plugin.subscription.clone_from(&parsed.subscription_url);
            }
        }
        return Ok(parsed);
    }
    if !input.contains(['\n', '\r']) && Path::new(input).is_file() {
        let mut data = Vec::new();
        tokio::fs::File::open(input)
            .await?
            .take(PACKAGE_SIZE_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .await?;
        return parse_document(data, input, None, installed_actions, validate_plugins).await;
    }
    let hint = if input.contains('\n') {
        "剪贴板脚本"
    } else {
        input
    };
    let mut parsed = parse_document(
        input.as_bytes().to_vec(),
        hint,
        None,
        installed_actions,
        validate_plugins,
    )
    .await?;
    if hint == input && parsed.package_id == digest(input.as_bytes()) {
        parsed.name = parsed
            .plugins
            .first()
            .map_or_else(|| "剪贴板扩展".into(), |plugin| plugin.name.clone());
        for plugin in &mut parsed.plugins {
            plugin.package_name.clone_from(&parsed.name);
        }
    }
    Ok(parsed)
}

fn is_drive_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub async fn parse_bytes(
    bytes: Vec<u8>,
    hint_name: &str,
    subscription_url: Option<String>,
    installed_actions: &[CustomAction],
) -> Result<ParsedPackage> {
    parse_bytes_with_options(bytes, hint_name, subscription_url, installed_actions, true).await
}

pub(super) async fn parse_bytes_with_options(
    bytes: Vec<u8>,
    hint_name: &str,
    subscription_url: Option<String>,
    installed_actions: &[CustomAction],
    validate_plugins: bool,
) -> Result<ParsedPackage> {
    let url = subscription_url
        .as_deref()
        .map(|url| web_url(&install::normalize_url_pub(url), None))
        .transpose()?;
    parse_document(bytes, hint_name, url, installed_actions, validate_plugins).await
}

async fn parse_document(
    bytes: Vec<u8>,
    hint: &str,
    origin: Option<Url>,
    installed: &[CustomAction],
    validate_plugins: bool,
) -> Result<ParsedPackage> {
    ensure!(bytes.len() <= PACKAGE_SIZE_LIMIT, "扩展包超过 32 MiB");
    let mut scan = Scan::default();
    scan.document(bytes, hint, origin.as_ref(), 0, true).await?;
    finish_scan(scan, hint, origin, Some(installed), validate_plugins).await
}

pub(super) async fn finish_scan(
    scan: Scan,
    hint: &str,
    origin: Option<Url>,
    installed: Option<&[CustomAction]>,
    validate_plugins: bool,
) -> Result<ParsedPackage> {
    let mut scan = scan;
    let mut meta = scan.meta.unwrap_or_default();
    if !meta.id.is_empty() {
        ensure!(valid_id(&meta.id), "扩展包 ID 不合法");
    }
    let subscription_url = match meta.update_url.as_deref() {
        Some(url) => Some(web_url(url, origin.as_ref())?.to_string()),
        None => origin.as_ref().map(ToString::to_string),
    };
    let package_id = if meta.id.is_empty() {
        digest(subscription_url.as_deref().unwrap_or(hint).as_bytes())
    } else {
        meta.id
    };
    if meta.name.trim().is_empty() {
        let raw = hint
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("扩展包");
        meta.name = install::smart_package_name_pub(
            raw,
            origin.as_ref().map_or(hint, Url::as_str),
            &scan.plugins,
        );
    }
    ensure!(!meta.version.trim().is_empty(), "扩展包版本不能为空");

    let mut plugin_ids = HashSet::new();
    for plugin in &mut scan.plugins {
        ensure!(valid_id(&plugin.id), "插件 ID 不合法");
        if !plugin_ids.insert(plugin.id.clone()) {
            bail!("扩展包包含重复的插件 ID：{}", plugin.id);
        }
        plugin.package_id.clone_from(&package_id);
        plugin.package_name.clone_from(&meta.name);
        plugin.subscription.clone_from(&subscription_url);
        plugin.auto_update = subscription_url.is_some();
        strip_plugin_secrets(&mut plugin.manifest, &mut plugin.config);
        if validate_plugins {
            install::validate_plugin(plugin)
                .await
                .with_context(|| format!("插件「{}」校验失败", plugin.name))?;
        }
        strip_plugin_secrets(&mut plugin.manifest, &mut plugin.config);
    }
    let builtin_revisions = workbench::WorkbenchState::default().revisions();
    for action in &mut scan.actions {
        validate_action(action)?;
        ensure!(
            !builtin_revisions
                .iter()
                .any(|factory| factory.id == action.id
                    && factory.version == action.version
                    && factory != action),
            "内置动作的出厂修订内容冲突：{} {}",
            action.id,
            action.version
        );
    }
    let mut revisions = BTreeMap::new();
    for action in scan.actions {
        let key = (action.id.clone(), action.version.clone());
        if let Some(previous) = revisions.insert(key, action.clone()) {
            ensure!(
                previous == action,
                "同一动作修订内容不一致：{} {}",
                action.id,
                action.version
            );
        }
    }
    let actions: Vec<_> = revisions.into_values().collect();
    let ids = workbench::builtin_action_ids()
        .into_iter()
        .chain(
            actions
                .iter()
                .chain(installed.into_iter().flatten())
                .map(|action| action.id.as_str()),
        )
        .collect();
    let mut workflows = BTreeMap::new();
    for flow in scan.workflows {
        if installed.is_some() {
            workbench::validate_workflow(&flow, &ids)?;
        }
        let id = flow.id.clone();
        if let Some(previous) = workflows.insert(id.clone(), flow.clone()) {
            ensure!(previous == flow, "扩展包包含冲突的流程 ID：{id}");
        }
    }
    Ok(ParsedPackage {
        package_id,
        name: meta.name,
        version: meta.version,
        author: meta.author,
        description: meta.description,
        homepage: meta.homepage,
        source_kind: scan.kind,
        subscription_url,
        plugins: scan.plugins,
        actions,
        workflows: workflows.into_values().collect(),
        notes: scan.notes,
        restore: None,
    })
}

fn validate_action(action: &mut CustomAction) -> Result<()> {
    if action.implementation_hash.is_empty() {
        action.implementation_hash =
            workbench::implementation_digest(&action.code, &action.implementation);
    }
    workbench::validate_action(action)?;
    if let ActionImplementation::Script { source } = &action.implementation {
        workbench::check_action_script_syntax(source)
            .with_context(|| format!("动作「{}」脚本语法错误", action.name))?;
    }
    Ok(())
}

pub(super) fn text(bytes: &[u8]) -> Result<&str> {
    Ok(std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}'))
}

pub(super) fn is_zip(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
    )
}

fn manifest_path(files: &Files, basename: &str) -> Option<String> {
    if files.contains_key(basename) {
        return Some(basename.into());
    }
    let (prefix, _) = files.keys().next()?.split_once('/')?;
    let prefix = format!("{prefix}/");
    let name = format!("{prefix}{basename}");
    (files.contains_key(&name) && files.keys().all(|key| key.starts_with(&prefix))).then_some(name)
}

fn lyrico_manifest(value: &Value) -> bool {
    value.get("capabilities").is_some() || value.get("entry").is_some()
}

fn read_lyrico(files: &Files, manifest_path: &str, limit: usize) -> Result<Plugin> {
    let mut manifest: Value = serde_json::from_str(text(&files[manifest_path])?)?;
    let (manifest, script) = if manifest.get(FLATTENED) == Some(&Value::Bool(true)) {
        manifest
            .as_object_mut()
            .context("Lyrico 清单必须是对象")?
            .remove(FLATTENED);
        let prefix = manifest_path
            .strip_suffix("manifest.json")
            .context("Lyrico 清单路径无效")?;
        let script = files
            .get(&format!("{prefix}source.js"))
            .context("插件入口不存在")?;
        ensure!(script.len() <= limit, "Lyrico 合并脚本超过大小上限");
        (manifest, text(script)?.to_owned())
    } else {
        install::unpack_lyrico_entries(files, manifest_path, limit)?
    };
    let kind = if manifest["foliumSourceBackup"] == true {
        Kind::FoliumSource
    } else {
        Kind::Lyrico
    };
    let mut plugin = install::make_pub(kind.clone(), manifest.clone(), script, None)?;
    if kind == Kind::FoliumSource {
        plugin.sources = json!({
            "localId": manifest["foliumSourceId"],
            "moduleId": manifest["foliumModuleId"],
            "definition": manifest["foliumSourceDefinition"],
        });
    }
    Ok(plugin)
}

impl Scan {
    fn load_lyrico(&mut self, files: &Files, manifest: &str, id: Option<&str>) -> Result<()> {
        let plugin = read_lyrico(
            files,
            manifest,
            PACKAGE_SIZE_LIMIT - self.lyrico_script_bytes,
        )?;
        check_id(id, [&plugin.id])?;
        self.lyrico_script_bytes += plugin.script.len();
        self.plugins.push(plugin);
        Ok(())
    }

    fn slots(&mut self, count: usize) -> Result<()> {
        ensure!(
            count <= PACKAGE_MAX_FILES - self.files,
            "扩展包文件超过 512 项"
        );
        self.files += count;
        Ok(())
    }

    fn remaining(&self) -> usize {
        PACKAGE_SIZE_LIMIT - self.expanded
    }

    async fn download(&mut self, url: &Url) -> Result<Vec<u8>> {
        self.slots(1)?;
        let bytes = install::download_bytes(url.as_str(), self.remaining()).await?;
        self.expanded += bytes.len();
        Ok(bytes)
    }

    pub(super) fn document<'a>(
        &'a mut self,
        bytes: Vec<u8>,
        hint: &'a str,
        origin: Option<&'a Url>,
        depth: usize,
        root: bool,
    ) -> ScanFuture<'a> {
        Box::pin(async move {
            if is_zip(&bytes) {
                ensure!(depth <= PACKAGE_MAX_NESTING, "ZIP 嵌套深度超过 2 层");
                if let Some(plugins) = install::parse_folium_bytes(bytes.clone()).await? {
                    if root {
                        self.kind = PackageSourceKind::FoliumSource;
                    }
                    self.plugins.extend(plugins);
                    return Ok(());
                }
                self.archive(bytes, origin, depth, root).await?;
                return Ok(());
            }
            let source = text(&bytes)?;
            if let Ok(value) = serde_json::from_str::<Value>(source) {
                if value.get("format").is_some()
                    && (value.get("schema_version").is_some() || value["format"] == MDPKG_FORMAT)
                {
                    if root {
                        self.kind = PackageSourceKind::MusicDeskPackage;
                    }
                    return self
                        .manifest(
                            serde_json::from_value(value)?,
                            None,
                            "",
                            origin,
                            depth,
                            root,
                        )
                        .await;
                }
                if let Some(entries) = value["plugins"].as_array() {
                    let origin = origin.context("Lyrico 订阅清单需要 HTTP(S) 地址")?;
                    if root {
                        self.kind = PackageSourceKind::LyricoBundle;
                    }
                    for entry in entries {
                        let link = if let Some(link) = entry["downloadUrl"].as_str() {
                            web_url(link, Some(origin))?
                        } else {
                            let asset =
                                entry["asset"].as_str().context("Lyrico 订阅缺少下载地址")?;
                            safe_path(asset)?;
                            web_url(asset, Some(origin))?
                        };
                        let bytes = self.download(&link).await?;
                        check_hash(&bytes, entry["sha256"].as_str())?;
                        let id = entry["id"].as_str().context("Lyrico 订阅缺少插件 ID")?;
                        self.plugin_payload(bytes, Some(id), Some(&link), depth)
                            .await?;
                    }
                    return Ok(());
                }
                if let Some(kind) = self.json_asset(value)? {
                    if root {
                        self.kind = kind;
                    }
                    return Ok(());
                }
            }
            if action_script(hint, source) {
                self.actions.push(read_action_source(source)?);
                if root {
                    self.kind = PackageSourceKind::LegacyAction;
                }
            } else {
                self.plugins.extend(
                    install::parse_bytes(bytes, origin.map(ToString::to_string))
                        .await
                        .context("未找到支持的扩展包、插件、动作或流程")?,
                );
                if root {
                    self.kind = PackageSourceKind::LxScript;
                }
            }
            Ok(())
        })
    }

    fn archive<'a>(
        &'a mut self,
        bytes: Vec<u8>,
        origin: Option<&'a Url>,
        depth: usize,
        root: bool,
    ) -> ScanFuture<'a> {
        Box::pin(async move {
            ensure!(depth <= PACKAGE_MAX_NESTING, "ZIP 嵌套深度超过 2 层");
            let remaining = self.remaining();
            let slots = PACKAGE_MAX_FILES - self.files;
            let (files, expanded, count) =
                tokio::task::spawn_blocking(move || read_zip(bytes, remaining, slots)).await??;
            self.slots(count)?;
            self.expanded += expanded;
            if let Some(name) = manifest_path(&files, MANIFEST) {
                if root {
                    self.kind = PackageSourceKind::MusicDeskPackage;
                }
                let prefix = name.strip_suffix(MANIFEST).unwrap_or_default();
                let manifest = serde_json::from_str(text(&files[&name])?)
                    .context("MusicDesk 扩展包清单无效")?;
                return self
                    .manifest(manifest, Some(&files), prefix, origin, depth, root)
                    .await;
            }
            if let Some(name) = manifest_path(&files, "manifest.json")
                && let Ok(value) = serde_json::from_str::<Value>(text(&files[&name])?)
                && value.get("format_version").is_some()
                && value.get("action").is_some()
            {
                let manifest: workbench::ActionPackageManifest = serde_json::from_value(value)?;
                ensure!(
                    manifest.format_version == workbench::ACTION_PACKAGE_FORMAT_VERSION,
                    "不支持的旧动作包版本"
                );
                safe_path(&manifest.entry)?;
                let prefix = name.strip_suffix("manifest.json").unwrap_or_default();
                let mut action = manifest.action;
                let entry = files
                    .get(&format!("{prefix}{}", manifest.entry))
                    .context("动作入口源码不存在")?;
                action.code = String::from_utf8(entry.clone()).context("动作源码不是 UTF-8")?;
                ensure!(!action.license.trim().is_empty(), "动作包必须声明许可证");
                self.actions.push(action);
                if root {
                    self.kind = PackageSourceKind::LegacyAction;
                }
                return Ok(());
            }

            let before = (self.plugins.len(), self.actions.len(), self.workflows.len());
            let mut lyrico_dirs = Vec::new();
            for (name, data) in &files {
                if let Some(prefix) = name.strip_suffix("manifest.json")
                    && (prefix.is_empty() || prefix.ends_with('/'))
                    && serde_json::from_slice::<Value>(without_bom(data))
                        .is_ok_and(|value| lyrico_manifest(&value))
                {
                    self.load_lyrico(&files, name, None)?;
                    lyrico_dirs.push(prefix);
                }
            }
            let mut only_lyrico = self.plugins.len() > before.0;
            for (name, data) in &files {
                let lower = name.to_ascii_lowercase();
                if is_zip(data) || lower.ends_with(".zip") || lower.ends_with(".mdpkg") {
                    self.archive(data.clone(), origin, depth + 1, false).await?;
                    only_lyrico = false;
                } else if lower.ends_with(".js") {
                    if lyrico_dirs.iter().any(|prefix| name.starts_with(prefix)) {
                        continue;
                    }
                    let source = text(data)?;
                    if action_script(&lower, source) {
                        self.actions.push(read_action_source(source)?);
                    } else if source.contains("lx")
                        || source.lines().take(30).any(|line| line.contains("@name"))
                    {
                        self.plugins
                            .extend(install::parse_bytes(data.clone(), None).await?);
                    } else {
                        self.notes.push(format!("已跳过 {name}"));
                        continue;
                    }
                    only_lyrico = false;
                } else if lower.ends_with(".json") {
                    let strict =
                        lower.ends_with(".mdflow.json") || lower.ends_with(".mdactions.json");
                    let value = serde_json::from_slice(without_bom(data));
                    let asset = match value {
                        Ok(value) => self.json_asset(value)?,
                        Err(error) if strict => {
                            return Err(error).with_context(|| format!("{name} 内容无效"));
                        }
                        Err(_) => None,
                    };
                    if asset.is_some() {
                        only_lyrico = false;
                    } else if strict {
                        bail!("{name} 没有有效的流程或动作定义");
                    }
                } else {
                    self.notes.push(format!("已跳过 {name}"));
                }
            }
            if root {
                ensure!(
                    before != (self.plugins.len(), self.actions.len(), self.workflows.len()),
                    "ZIP 内没有支持的插件、动作或流程"
                );
                self.kind = if only_lyrico {
                    PackageSourceKind::LyricoBundle
                } else {
                    PackageSourceKind::MixedZip
                };
            }
            Ok(())
        })
    }

    async fn manifest(
        &mut self,
        manifest: PackageManifest,
        files: Option<&Files>,
        prefix: &str,
        origin: Option<&Url>,
        depth: usize,
        root: bool,
    ) -> Result<()> {
        ensure!(
            manifest.format == MDPKG_FORMAT && manifest.schema_version == MDPKG_SCHEMA_VERSION,
            "不支持的 MusicDesk 扩展包格式或版本"
        );
        ensure!(
            manifest.package.id.is_empty() || valid_id(&manifest.package.id),
            "扩展包 ID 不合法"
        );
        ensure!(
            manifest.plugins.len() + manifest.actions.len() + manifest.workflows.len()
                <= PACKAGE_MAX_FILES,
            "扩展包清单条目超过 512 项"
        );
        if root {
            self.meta = Some(manifest.package);
        }
        let mut paths = HashSet::new();
        for path in manifest
            .plugins
            .iter()
            .filter_map(|entry| entry.path.as_deref())
            .chain(
                manifest
                    .actions
                    .iter()
                    .filter_map(|entry| entry.path.as_deref()),
            )
            .chain(
                manifest
                    .workflows
                    .iter()
                    .filter_map(|entry| entry.path.as_deref()),
            )
        {
            ensure!(
                paths.insert(path.trim_end_matches('/')),
                "清单路径重复：{path}"
            );
        }
        for entry in manifest.plugins {
            exactly_one(&[
                entry.path.is_some(),
                entry.url.is_some(),
                entry.script.is_some(),
            ])?;
            if let Some(path) = entry.path.as_deref() {
                let path = path.trim_end_matches('/');
                safe_path(path)?;
                let name = format!("{prefix}{path}");
                let files = files.context("本地路径引用必须放在 ZIP 扩展包内")?;
                let manifest = if name.ends_with("/manifest.json") {
                    name.clone()
                } else {
                    format!("{name}/manifest.json")
                };
                if files.contains_key(&manifest) {
                    ensure!(
                        entry.sha256.is_none(),
                        "Lyrico 目录请打包为 ZIP 后设置 SHA-256"
                    );
                    self.load_lyrico(files, &manifest, entry.id.as_deref())?;
                    continue;
                }
            }
            let (bytes, base) = self
                .payload(
                    files,
                    prefix,
                    origin,
                    entry.path.as_deref(),
                    entry.url.as_deref(),
                    entry.script.map(String::into_bytes),
                    entry.sha256.as_deref(),
                )
                .await?;
            self.plugin_payload(bytes, entry.id.as_deref(), base.as_ref(), depth)
                .await?;
        }
        for entry in manifest.actions {
            exactly_one(&[
                entry.path.is_some(),
                entry.url.is_some(),
                entry.source.is_some(),
                entry.action.is_some(),
            ])?;
            let before = self.actions.len();
            if let Some(action) = entry.action {
                check_hash(&serde_json::to_vec(&action)?, entry.sha256.as_deref())?;
                self.actions.push(action);
            } else {
                let (bytes, _) = self
                    .payload(
                        files,
                        prefix,
                        origin,
                        entry.path.as_deref(),
                        entry.url.as_deref(),
                        entry.source.map(String::into_bytes),
                        entry.sha256.as_deref(),
                    )
                    .await?;
                if let Ok(value) = serde_json::from_str(text(&bytes)?) {
                    ensure!(
                        self.json_asset(value)? == Some(PackageSourceKind::LegacyAction),
                        "动作条目内容无效"
                    );
                } else {
                    self.actions.push(read_action_source(text(&bytes)?)?);
                }
            }
            ensure!(self.actions.len() > before, "动作条目为空");
            check_id(
                entry.id.as_deref(),
                self.actions[before..].iter().map(|action| &action.id),
            )?;
        }
        for entry in manifest.workflows {
            exactly_one(&[
                entry.path.is_some(),
                entry.url.is_some(),
                entry.workflow.is_some(),
                entry.bundle.is_some(),
            ])?;
            let before = self.workflows.len();
            if let Some(workflow) = entry.workflow {
                check_hash(&serde_json::to_vec(&workflow)?, entry.sha256.as_deref())?;
                self.workflows.push(workflow);
            } else if let Some(bundle) = entry.bundle {
                check_hash(&serde_json::to_vec(&bundle)?, entry.sha256.as_deref())?;
                self.flow_bundle(bundle)?;
            } else {
                let (bytes, _) = self
                    .payload(
                        files,
                        prefix,
                        origin,
                        entry.path.as_deref(),
                        entry.url.as_deref(),
                        None,
                        entry.sha256.as_deref(),
                    )
                    .await?;
                let value: Value = serde_json::from_str(text(&bytes)?)?;
                if value.get("workflows").is_some() {
                    self.flow_bundle(serde_json::from_value(value)?)?;
                } else {
                    self.workflows.push(serde_json::from_value(value)?);
                }
            }
            ensure!(self.workflows.len() > before, "流程条目为空");
            check_id(
                entry.id.as_deref(),
                self.workflows[before..].iter().map(|flow| &flow.id),
            )?;
        }
        Ok(())
    }

    async fn plugin_payload(
        &mut self,
        bytes: Vec<u8>,
        id: Option<&str>,
        origin: Option<&Url>,
        depth: usize,
    ) -> Result<()> {
        let before = self.plugins.len();
        if is_zip(&bytes) {
            let other = (self.actions.len(), self.workflows.len());
            self.archive(bytes, origin, depth + 1, false).await?;
            ensure!(
                other == (self.actions.len(), self.workflows.len()),
                "插件条目含有动作或流程"
            );
        } else {
            let mut plugins = install::parse_bytes(bytes, origin.map(ToString::to_string)).await?;
            if let Some(id) = id {
                plugins[0].id = id.to_owned();
                plugins[0].manifest["id"] = json!(id);
            }
            self.plugins.extend(plugins);
        }
        ensure!(self.plugins.len() > before, "插件条目为空");
        check_id(id, self.plugins[before..].iter().map(|plugin| &plugin.id))
    }

    #[allow(clippy::too_many_arguments)]
    async fn payload(
        &mut self,
        files: Option<&Files>,
        prefix: &str,
        origin: Option<&Url>,
        path: Option<&str>,
        url: Option<&str>,
        inline: Option<Vec<u8>>,
        hash: Option<&str>,
    ) -> Result<(Vec<u8>, Option<Url>)> {
        let (bytes, base) = if let Some(path) = path {
            safe_path(path)?;
            let bytes = files
                .and_then(|files| files.get(&format!("{prefix}{path}")))
                .with_context(|| format!("扩展包缺少文件：{path}"))?
                .clone();
            (bytes, None)
        } else if let Some(url) = url {
            let url = web_url(url, origin)?;
            (self.download(&url).await?, Some(url))
        } else {
            (inline.context("扩展包条目缺少载荷")?, None)
        };
        check_hash(&bytes, hash)?;
        Ok((bytes, base))
    }

    fn json_asset(&mut self, value: Value) -> Result<Option<PackageSourceKind>> {
        if value.get("workflows").is_some() && value.get("format_version").is_some() {
            self.flow_bundle(serde_json::from_value(value)?)?;
            return Ok(Some(PackageSourceKind::LegacyWorkflow));
        }
        let actions = if value.get("actions").is_some() && value.get("format_version").is_some() {
            let bundle: ActionBatchBundle = serde_json::from_value(value)?;
            ensure!(
                bundle.format_version == workbench::ACTION_PACKAGE_FORMAT_VERSION,
                "不支持的批量动作版本"
            );
            bundle.actions
        } else if value.is_array() {
            let Ok(actions) = serde_json::from_value::<Vec<CustomAction>>(value) else {
                return Ok(None);
            };
            actions
        } else if value.get("id").is_some() && value.get("inputs").is_some() {
            let Ok(action) = serde_json::from_value::<CustomAction>(value) else {
                return Ok(None);
            };
            vec![action]
        } else {
            return Ok(None);
        };
        if actions.is_empty() {
            return Ok(None);
        }
        self.actions.extend(actions);
        Ok(Some(PackageSourceKind::LegacyAction))
    }

    fn flow_bundle(&mut self, bundle: WorkflowBundle) -> Result<()> {
        ensure!(
            bundle.format_version == workbench::WORKFLOW_FORMAT_VERSION,
            "不支持的流程包版本"
        );
        self.actions.extend(bundle.custom_actions);
        self.workflows.extend(bundle.workflows);
        Ok(())
    }
}

fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

pub(super) fn read_zip(
    bytes: Vec<u8>,
    limit: usize,
    slots: usize,
) -> Result<(Files, usize, usize)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(zip.len() <= slots, "ZIP 超过文件数量上限");
    let mut files = BTreeMap::new();
    let mut expanded = 0;
    for index in 0..zip.len() {
        let file = zip.by_index(index)?;
        let name = file.name().trim_end_matches('/').to_owned();
        safe_path(&name).context("ZIP 路径越界或不合法")?;
        ensure!(
            file.enclosed_name().is_some() && !file.is_symlink(),
            "ZIP 路径越界或为符号链接：{name}"
        );
        if file.is_dir() {
            continue;
        }
        let remaining = limit - expanded;
        ensure!(file.size() <= remaining as u64, "ZIP 超过解压总量上限");
        let mut data = Vec::new();
        file.take(remaining as u64 + 1).read_to_end(&mut data)?;
        ensure!(data.len() <= remaining, "ZIP 超过解压总量上限");
        expanded += data.len();
        ensure!(
            files.insert(name.clone(), data).is_none(),
            "ZIP 路径重复：{name}"
        );
    }
    Ok((files, expanded, zip.len()))
}

fn action_script(name: &str, source: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".mdaction.js") || source.contains("@musicdesk-action")
}

pub(super) fn read_action_source(source: &str) -> Result<CustomAction> {
    if let Some((definition, body)) = source
        .strip_prefix(ACTION_DEFINITION)
        .and_then(|source| source.split_once('\n'))
    {
        let action: CustomAction = serde_json::from_str(definition)?;
        ensure!(
            body.trim() == workbench::action_source::render_action_source(&action).trim(),
            "动作源码与包内动作定义不一致"
        );
        return Ok(action);
    }
    workbench::action_source::parse_action_source(source, None)
}

fn exactly_one(forms: &[bool]) -> Result<()> {
    ensure!(
        forms.iter().filter(|present| **present).count() == 1,
        "扩展包条目需要且只能指定一种载荷"
    );
    Ok(())
}

fn check_id<'a>(id: Option<&str>, actual: impl IntoIterator<Item = &'a String>) -> Result<()> {
    if let Some(id) = id {
        ensure!(
            valid_id(id) && actual.into_iter().all(|actual| actual == id),
            "清单与资产身份不一致：{id}"
        );
    }
    Ok(())
}

pub(super) fn secret_keys(manifest: &Value) -> Vec<String> {
    manifest["configFields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|field| field["type"] == "password" || field["secret"] == true)
        .filter_map(|field| field["key"].as_str().map(str::to_owned))
        .collect()
}

pub(super) fn strip_plugin_secrets(manifest: &mut Value, config: &mut Value) {
    for key in secret_keys(manifest) {
        if let Some(config) = config.as_object_mut() {
            config.remove(&key);
        }
        if let Some(settings) = manifest.get_mut("config").and_then(Value::as_object_mut) {
            settings.remove(&key);
        }
        if let Some(object) = manifest.as_object_mut() {
            object.remove(&key);
        }
    }
    if let Some(fields) = manifest
        .get_mut("configFields")
        .and_then(Value::as_array_mut)
    {
        for field in fields
            .iter_mut()
            .filter(|field| field["type"] == "password" || field["secret"] == true)
        {
            if let Some(field) = field.as_object_mut() {
                field.remove("defaultValue");
                field.remove("default");
                field.remove("value");
            }
        }
    }
}

pub fn export_mdpkg_zip(
    meta: PackageMeta,
    plugins: &[Plugin],
    actions: &[CustomAction],
    workflows: &[Workflow],
) -> Result<Vec<u8>> {
    ensure!(meta.id.is_empty() || valid_id(&meta.id), "扩展包 ID 不合法");
    let mut manifest = PackageManifest {
        format: MDPKG_FORMAT.into(),
        schema_version: MDPKG_SCHEMA_VERSION,
        package: meta,
        plugins: Vec::new(),
        actions: Vec::new(),
        workflows: Vec::new(),
    };
    let mut files: Files = BTreeMap::new();
    for plugin in plugins {
        ensure!(valid_id(&plugin.id), "插件 ID 不合法");
        let mut definition = plugin.manifest.clone();
        for key in secret_keys(&definition) {
            let defaults = definition["configFields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|field| field["key"] == key)
                .flat_map(|field| [&field["defaultValue"], &field["value"]]);
            for value in defaults.chain([
                &plugin.config[&key],
                &definition["config"][&key],
                &definition[&key],
            ]) {
                if let Some(secret) = value.as_str().filter(|secret| !secret.is_empty()) {
                    let encoded = serde_json::to_string(secret)?;
                    ensure!(
                        !plugin.script.contains(secret) && !plugin.script.contains(&encoded),
                        "插件「{}」源码包含敏感配置值，无法安全导出",
                        plugin.name
                    );
                }
            }
        }
        strip_plugin_secrets(&mut definition, &mut Value::Null);
        let path = if plugin.kind == Kind::Lx {
            let path = format!("plugins/{}.js", plugin.id);
            insert_file(&mut files, path.clone(), plugin.script.as_bytes().to_vec())?;
            path
        } else if plugin.kind == Kind::FoliumSource {
            let path = format!("plugins/{}", plugin.id);
            definition["foliumSourceBackup"] = Value::Bool(true);
            definition[FLATTENED] = Value::Bool(true);
            insert_file(
                &mut files,
                format!("{path}/manifest.json"),
                serde_json::to_vec_pretty(&definition)?,
            )?;
            insert_file(
                &mut files,
                format!("{path}/source.js"),
                plugin.script.as_bytes().to_vec(),
            )?;
            path
        } else {
            let path = format!("plugins/{}", plugin.id);
            definition[FLATTENED] = Value::Bool(true);
            insert_file(
                &mut files,
                format!("{path}/manifest.json"),
                serde_json::to_vec_pretty(&definition)?,
            )?;
            insert_file(
                &mut files,
                format!("{path}/source.js"),
                plugin.script.as_bytes().to_vec(),
            )?;
            path
        };
        manifest.plugins.push(ManifestPluginEntry {
            id: Some(plugin.id.clone()),
            path: Some(path),
            ..Default::default()
        });
    }
    let mut action_ids = HashSet::new();
    for (index, action) in actions.iter().enumerate() {
        ensure!(
            valid_id(&action.id) && action_ids.insert((&action.id, &action.version)),
            "动作 ID 或修订不合法"
        );
        let path = format!("actions/{}-{index}.mdaction.js", action.id);
        insert_file(&mut files, path.clone(), export_action_source(action)?)?;
        manifest.actions.push(ManifestActionEntry {
            id: Some(action.id.clone()),
            path: Some(path),
            ..Default::default()
        });
    }
    for flow in workflows {
        ensure!(valid_id(&flow.id), "流程 ID 不合法");
        let path = format!("workflows/{}.mdflow.json", flow.id);
        let bundle = WorkflowBundle {
            format_version: workbench::WORKFLOW_FORMAT_VERSION,
            workflows: vec![flow.clone()],
            custom_actions: Vec::new(),
        };
        insert_file(
            &mut files,
            path.clone(),
            serde_json::to_vec_pretty(&bundle)?,
        )?;
        manifest.workflows.push(ManifestWorkflowEntry {
            id: Some(flow.id.clone()),
            path: Some(path),
            ..Default::default()
        });
    }
    insert_file(
        &mut files,
        MANIFEST.into(),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    ensure!(
        files.len() <= PACKAGE_MAX_FILES
            && files.values().map(Vec::len).sum::<usize>() <= PACKAGE_SIZE_LIMIT,
        "导出扩展包超过大小或文件数量上限"
    );
    let data = write_zip(files)?;
    ensure!(data.len() <= PACKAGE_SIZE_LIMIT, "导出扩展包超过 32 MiB");
    Ok(data)
}

pub(super) fn export_action_source(action: &CustomAction) -> Result<Vec<u8>> {
    let definition = serde_json::to_string(action)?
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    Ok(format!(
        "{ACTION_DEFINITION}{definition}\n{}",
        workbench::action_source::render_action_source(action)
    )
    .into_bytes())
}

pub(super) fn write_zip(files: Files) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, data) in files {
        zip.start_file(path, options)?;
        zip.write_all(&data)?;
    }
    Ok(zip.finish()?.into_inner())
}

pub(super) fn insert_file(files: &mut Files, path: String, bytes: Vec<u8>) -> Result<()> {
    ensure!(
        files.insert(path.clone(), bytes).is_none(),
        "导出路径重复：{path}"
    );
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::{
        ACTION_DEFINITION, MDPKG_FORMAT, PACKAGE_MAX_FILES, PACKAGE_MAX_NESTING,
        PACKAGE_SIZE_LIMIT, PackageMeta, PackageSourceKind, export_mdpkg_zip,
        parse_bytes_with_options, read_zip,
    };
    use crate::{
        plugins::install,
        workbench::{self, CustomAction, Workflow, WorkflowStep},
    };
    use serde_json::json;
    use std::io::{Cursor, Write};

    pub(crate) const LX_SCRIPT: &str =
        "/**\n * @name Fixture LX\n * @version 1.0.0\n */\nconst lxFixture = true;";

    pub(crate) fn action(id: &str, version: &str, ret: i32) -> CustomAction {
        let source = format!(
            "/**\n * @musicdesk-action\n * @id {id}\n * @name Fixture {id}\n * @version {version}\n * @group Test fixtures\n */\nfunction run() {{ return {ret}; }}"
        );
        workbench::action_source::parse_action_source(&source, None).unwrap()
    }

    pub(crate) fn flow(id: &str, version: &str, action: &CustomAction) -> Workflow {
        Workflow {
            id: id.into(),
            name: format!("Fixture {id}"),
            version: version.into(),
            steps: vec![WorkflowStep {
                id: "first".into(),
                action_id: action.id.clone(),
                action_version: action.version.clone(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, data) in files {
            archive
                .start_file(*path, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn manifest_and_zip_round_trip_preserve_definitions_without_secrets() {
        let mut action = action("user.roundtrip", "1.0.0", 2);
        action.license = "Apache-2.0".into();
        action.description = "第一行\n第二行".into();
        action.idempotent = true;
        let flow = flow("flow.roundtrip", "1.0.0", &action);
        let input = json!({
            "format": MDPKG_FORMAT, "schema_version": 1,
            "package": {"id":"test.roundtrip", "name":"回读"},
            "plugins": [{"id":"lx.fixture", "script":LX_SCRIPT}],
            "actions": [{"action": action}], "workflows": [{"workflow": flow}]
        });
        let package = parse_bytes_with_options(
            serde_json::to_vec(&input).unwrap(),
            "unrelated.dat",
            None,
            &[],
            false,
        )
        .await
        .unwrap();
        assert_eq!(package.package_id, "test.roundtrip");
        assert_eq!(package.version, "1.0.0");
        assert_eq!(package.actions, [action.clone()]);
        assert_eq!(package.workflows.as_slice(), std::slice::from_ref(&flow));
        let plugin_manifest = json!({
            "id":"lyrico.fixture", "name":"Fixture Lyrico", "versionName":"3.0.0", "entry":"custom.js",
            "includeDirs":["util"], "strings":{"label":"测试"}, "capabilities":["getLyrics"],
            "config":{"password":"inline-config-secret", "token":"inline-config-token"},
            "configFields":[
                {"key":"password", "type":"password", "defaultValue":"private-password", "value":"private-value"},
                {"key":"token", "secret":true, "defaultValue":"private-token"},
                {"key":"region", "defaultValue":"ordinary-region"}
            ]
        });
        let mut plugin = install::make_pub(
            crate::plugins::Kind::Lyrico,
            plugin_manifest,
            "const source = {};".into(),
            None,
        )
        .unwrap();
        plugin.config["token"] = json!("private-config");
        let mut folium = install::make_pub(
            crate::plugins::Kind::FoliumSource,
            json!({
                "folium":2, "id":"folium.sample.fixture", "name":"Fixture source",
                "version":"1.0.0", "versionName":"1.0.0", "client":"client.mjs",
                "capabilities":["search","musicUrl"], "foliumModuleId":"sample",
                "foliumSourceId":"fixture", "foliumSourceDefinition":{"id":"fixture","requires":["search@1","playback.audio@1"]},
                "sources":[{"id":"fixture","name":"Fixture source","requires":["search@1","playback.audio@1"]}]
            }),
            "export default function activate(folium) {}".into(),
            None,
        )
        .unwrap();
        folium.sources = json!({"localId":"fixture","moduleId":"sample"});
        let plugins = [package.plugins[0].clone(), plugin.clone(), folium.clone()];
        let bytes = export_mdpkg_zip(
            PackageMeta {
                id: package.package_id,
                name: package.name,
                ..Default::default()
            },
            &plugins,
            &package.actions,
            &package.workflows,
        )
        .unwrap();
        let (files, _, _) = read_zip(bytes.clone(), PACKAGE_SIZE_LIMIT, PACKAGE_MAX_FILES).unwrap();
        assert!(files.keys().any(|name| name.ends_with(".mdaction.js")
            && files[name].starts_with(ACTION_DEFINITION.as_bytes())));
        let payload = files
            .values()
            .map(|bytes| String::from_utf8_lossy(bytes))
            .collect::<Vec<_>>()
            .join("\n");
        for secret in [
            "private-password",
            "private-value",
            "private-token",
            "private-config",
            "inline-config-secret",
            "inline-config-token",
        ] {
            assert!(!payload.contains(secret));
        }
        assert!(payload.contains("ordinary-region"));
        let restored = parse_bytes_with_options(bytes, "archive.dat", None, &[], false)
            .await
            .unwrap();
        assert_eq!(restored.actions, [action]);
        assert_eq!(restored.workflows, [flow]);
        for (restored, expected) in restored.plugins.iter().zip(&plugins) {
            assert_eq!(restored.id, expected.id);
            assert_eq!(restored.script, expected.script);
            assert_eq!(restored.capabilities, expected.capabilities);
        }
        assert_eq!(
            restored.plugins[1].manifest["strings"],
            plugin.manifest["strings"]
        );
        assert_eq!(
            restored.plugins[1].config,
            json!({"region":"ordinary-region"})
        );
        assert_eq!(restored.plugins[2].kind, crate::plugins::Kind::FoliumSource);
        assert_eq!(restored.plugins[2].sources["localId"], "fixture");
    }

    #[tokio::test]
    async fn unified_import_recognizes_folium_source_archive() {
        let manifest = br#"{"folium":2,"id":"fixture-mod","name":"Fixture","version":"1.0.0","client":"client.mjs","sources":[{"id":"music","name":{"zh-CN":"Fixture Music"},"requires":["search@1","playback.audio@1"]}]}"#;
        let client = b"export default function activate(folium) { folium.sources.register({id:'music',capabilities:{'search@1':{searchSongs:()=>[]},'playback.audio@1':{getAudioSource:()=>null}}}); }";
        let archive = zip(&[("mod.json", manifest), ("client.mjs", client)]);
        let parsed = parse_bytes_with_options(archive, "folium-source.zip", None, &[], false)
            .await
            .unwrap();
        assert_eq!(parsed.source_kind, PackageSourceKind::FoliumSource);
        assert_eq!(parsed.plugins.len(), 1);
        assert_eq!(parsed.plugins[0].kind, crate::plugins::Kind::FoliumSource);
        assert_eq!(parsed.plugins[0].id, "folium.fixture-mod.music");
    }

    #[tokio::test]
    async fn mixed_zip_classifies_lyrico_once_and_deduplicates_bundle_actions() {
        let action = action("user.mixed", "1.0.0", 1);
        let flow = flow("flow.mixed", "1.0.0", &action);
        let action_source = "/**\n * @musicdesk-action\n * @id user.mixed\n * @name Fixture user.mixed\n * @version 1.0.0\n * @group Test fixtures\n */\nfunction run() { return 1; }";
        let plugin_manifest =
            br#"{"id":"lyrico.mixed","capabilities":["getLyrics"],"entry":"source.js"}"#;
        let flow_json = serde_json::to_vec(
            &json!({"format_version": 1, "workflows":[flow], "custom_actions":[action]}),
        )
        .unwrap();
        let nested = zip(&[("unknown-name.mdflow.json", &flow_json)]);
        let archive = zip(&[
            ("plugin.js", LX_SCRIPT.as_bytes()),
            ("meta/manifest.json", plugin_manifest),
            ("meta/source.js", LX_SCRIPT.as_bytes()),
            ("step.mdaction.js", action_source.as_bytes()),
            ("nested.zip", &nested),
            ("README.md", b"ignored"),
        ]);
        let parsed = parse_bytes_with_options(archive, "mixed.zip", None, &[], false)
            .await
            .unwrap();
        assert_eq!(parsed.source_kind, PackageSourceKind::MixedZip);
        assert_eq!(parsed.plugins.len(), 2);
        assert!(
            parsed
                .plugins
                .iter()
                .any(|plugin| plugin.id == "lyrico.mixed")
        );
        assert_eq!(parsed.actions, [action]);
        assert_eq!(parsed.workflows, [flow]);
        assert!(parsed.notes.iter().any(|note| note.contains("README.md")));
    }

    #[tokio::test]
    async fn rejects_unsafe_paths_and_oversized_or_deep_archives() {
        let traversal = zip(&[("dir/../escape.js", LX_SCRIPT.as_bytes())]);
        let error = parse_bytes_with_options(traversal, "bad.zip", None, &[], false)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("ZIP 路径"));
        let mut archive = zip(&[("plugin.js", LX_SCRIPT.as_bytes())]);
        for _ in 0..PACKAGE_MAX_NESTING {
            archive = zip(&[("nested.zip", &archive)]);
        }
        parse_bytes_with_options(archive.clone(), "ok.zip", None, &[], false)
            .await
            .unwrap();
        let archive = zip(&[("nested.zip", &archive)]);
        let error = parse_bytes_with_options(archive, "bad.zip", None, &[], false)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("ZIP 嵌套"));
        assert!(read_zip(zip(&[("large", b"1234")]), 3, PACKAGE_MAX_FILES).is_err());
        assert!(read_zip(zip(&[("one", b""), ("two", b"")]), PACKAGE_SIZE_LIMIT, 1).is_err());
    }

    #[tokio::test]
    async fn rejects_credential_urls_invalid_js_and_unauthorized_flow_references() {
        let invalid = super::parse_input("https://user:pass@example.invalid/package".into(), &[])
            .await
            .unwrap_err();
        assert!(invalid.to_string().contains("HTTP(S)"));
        let script = b"/** @musicdesk-action */\nfunction run( {";
        let error =
            parse_bytes_with_options(script.to_vec(), "fixture.mdaction.js", None, &[], false)
                .await
                .unwrap_err();
        assert!(error.to_string().contains("脚本语法错误"));
        let action = action("user.missing", "2.0.0", 2);
        let flow = flow("flow.missing", "1.0.0", &action);
        let json = serde_json::to_vec(
            &json!({"format_version":1, "workflows":[flow], "custom_actions":[]}),
        )
        .unwrap();
        assert!(
            parse_bytes_with_options(json.clone(), "unknown", None, &[], false)
                .await
                .is_err()
        );
        assert!(
            parse_bytes_with_options(json, "unknown", None, &[action], false)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn shipped_playlist_batch_pipeline_packages_parse_and_stay_in_sync() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../workflows/playlist-batch-pipeline");
        let mdpkg = super::parse_input(
            root.join("playlist-batch-pipeline.mdpkg.json")
                .to_string_lossy()
                .into_owned(),
            &[],
        )
        .await
        .expect("mdpkg should parse");
        assert_eq!(mdpkg.source_kind, PackageSourceKind::MusicDeskPackage);
        assert_eq!(mdpkg.version, "1.2.0");
        assert_eq!(mdpkg.actions.len(), 3);
        assert_eq!(mdpkg.workflows.len(), 1);
        assert_eq!(mdpkg.workflows[0].version, "1.2.0");

        let mdflow = super::parse_input(
            root.join("playlist-batch-pipeline.mdflow.json")
                .to_string_lossy()
                .into_owned(),
            &[],
        )
        .await
        .expect("mdflow should parse");
        assert_eq!(mdflow.actions, mdpkg.actions);
        assert_eq!(mdflow.workflows, mdpkg.workflows);

        let mdactions = super::parse_input(
            root.join("playlist-batch-actions.mdactions.json")
                .to_string_lossy()
                .into_owned(),
            &[],
        )
        .await
        .expect("mdactions should parse");
        assert_eq!(mdactions.actions, mdpkg.actions);

        for file in [
            "user.playlist_extract_pro.mdaction.js",
            "user.playlist_select_tracks.mdaction.js",
            "user.rename_and_move_track.mdaction.js",
        ] {
            let parsed = super::parse_input(
                root.join("actions")
                    .join(file)
                    .to_string_lossy()
                    .into_owned(),
                &[],
            )
            .await
            .expect("mdaction.js should parse");
            assert_eq!(parsed.actions.len(), 1);
            let single = &parsed.actions[0];
            let bundled = mdpkg
                .actions
                .iter()
                .find(|item| item.id == single.id)
                .expect("matching bundled action");
            assert_eq!(single.version, "1.2.0");
            assert_eq!(single.target, bundled.target);
            assert_eq!(single.category, bundled.category);
            assert_eq!(single.inputs, bundled.inputs);
            assert_eq!(single.outputs, bundled.outputs);
        }
    }
}
