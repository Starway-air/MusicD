use super::{
    InstalledPackage, ManagedAssetKind, PackageMeta, PackageSourceKind, ParsedPackage,
    export_mdpkg_zip, format,
};
use crate::{
    plugins::{Catalog, Plugin},
    workbench::{self, CustomAction, WorkbenchState, Workflow, WorkflowBundle},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::{Cursor, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
use tokio::io::AsyncReadExt;

const MANIFEST: &str = "musicdesk-backup.json";
const FORMAT: &str = "musicdesk-backup";
const LIMIT: usize = 256 * 1024 * 1024;
const FILE_LIMIT: usize = 8_192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Packages,
    Actions,
    Workflows,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Packages, Self::Actions, Self::Workflows];

    pub fn label(self) -> &'static str {
        match self {
            Self::Packages => "已安装扩展包",
            Self::Actions => "独立自定义动作",
            Self::Workflows => "独立流程",
        }
    }
}

pub type Selection = HashSet<(Group, String)>;

pub struct Item {
    pub group: Group,
    pub id: String,
    pub name: String,
    pub summary: String,
}

impl Item {
    pub fn key(&self) -> (Group, String) {
        (self.group, self.id.clone())
    }
}

pub fn inventory(packages: &[InstalledPackage], state: &WorkbenchState) -> Vec<Item> {
    let factory = WorkbenchState::default().revisions();
    let owned = |kind, id: &str| packages.iter().any(|package| package.contains(kind, id));
    let packages_iter = packages.iter().map(|package| Item {
        group: Group::Packages,
        id: package.id.clone(),
        name: package.display_name().to_owned(),
        summary: format!(
            "{} 个音源 · {} 个动作 · {} 个流程{}",
            package.plugin_ids.len(),
            package.actions.len(),
            package.workflows.len(),
            if package.subscription_url.is_some() {
                " · 订阅"
            } else {
                ""
            },
        ),
    });
    let actions = state.custom_actions.iter().filter_map(|action| {
        if owned(ManagedAssetKind::Action, &action.id) {
            return None;
        }
        let builtin = workbench::builtin_action_ids().contains(&action.id.as_str());
        if builtin
            && factory
                .iter()
                .any(|base| base.id == action.id && base.code == action.code)
        {
            return None;
        }
        Some(Item {
            group: Group::Actions,
            id: action.id.clone(),
            name: action.name.clone(),
            summary: if builtin {
                format!("已改写内置 · {}", action.id)
            } else {
                action.id.clone()
            },
        })
    });
    let flows = state
        .workflows
        .iter()
        .filter(|flow| !owned(ManagedAssetKind::Workflow, &flow.id))
        .map(|flow| Item {
            group: Group::Workflows,
            id: flow.id.clone(),
            name: flow.name.clone(),
            summary: format!("{} 个步骤 · {}", flow.steps.len(), flow.id),
        });
    packages_iter.chain(actions).chain(flows).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct PackagePolicy {
    pub source_kind: PackageSourceKind,
    pub auto_update: bool,
    pub interval_hours: u64,
    pub custom_name: Option<String>,
    plugins: BTreeMap<String, PluginPolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PluginPolicy {
    enabled: bool,
    custom_name: Option<String>,
    disabled_capabilities: Vec<String>,
    disabled_sub_sources: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct RestoreGroup {
    pub(super) policy: Option<PackagePolicy>,
    pub action_heads: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    schema_version: u32,
    packages: Vec<PackageEntry>,
    actions: Vec<ActionEntry>,
    workflows: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    path: String,
}

#[derive(Serialize, Deserialize)]
struct PackageEntry {
    #[serde(flatten)]
    entry: Entry,
    policy: PackagePolicy,
    action_heads: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct ActionEntry {
    #[serde(flatten)]
    entry: Entry,
    revisions: Vec<String>,
}

#[derive(Default)]
pub struct Report {
    pub packages: usize,
    pub plugins: usize,
    pub actions: usize,
    pub workflows: usize,
    pub skipped: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        format!(
            "已导出 {} 个扩展包、{} 个音源、{} 个动作、{} 个流程",
            self.packages, self.plugins, self.actions, self.workflows
        )
    }
}

fn sensitive_key(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    [
        "apikey",
        "accesstoken",
        "refreshtoken",
        "authtoken",
        "clientsecret",
        "privatekey",
        "credential",
        "password",
        "authorization",
        "secretkey",
        "cookie",
    ]
    .iter()
    .any(|suffix| normalized.ends_with(suffix))
        || matches!(
            normalized.as_str(),
            "token" | "secret" | "key" | "signature" | "sig"
        )
}

fn url_has_credentials(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        !url.username().is_empty()
            || url.password().is_some()
            || url
                .query_pairs()
                .any(|(key, value)| sensitive_key(&key) && !value.is_empty())
    })
}

fn literal_secret(value: &str) -> bool {
    let value = value.trim();
    ["sk-", "ghp_", "gho_", "github_pat_", "xoxb-", "AKIA"]
        .iter()
        .any(|prefix| value.starts_with(prefix) && value.len() > prefix.len() + 8)
        || value
            .strip_prefix("Bearer ")
            .is_some_and(|token| !token.trim().is_empty() && !token.contains("${"))
        || value
            .strip_prefix("Basic ")
            .is_some_and(|token| !token.trim().is_empty() && !token.contains("${"))
        || value.contains("PRIVATE KEY-----")
        || url_has_credentials(value)
}

fn hardcoded_secret(source: &str, declared: &[String]) -> bool {
    let mut chars = source.char_indices();
    let mut previous = "";
    while let Some((start, character)) = chars.next() {
        if !matches!(character, '\'' | '"' | '`') {
            continue;
        }
        let mut end = start + 1;
        let mut closed = false;
        while let Some((offset, next)) = chars.next() {
            if next == character {
                end = offset;
                closed = true;
                break;
            }
            if next == '\\' {
                chars.next();
            }
        }
        if !closed {
            break;
        }
        let value = &source[start + 1..end];
        let prefix = source[..start].trim_end();
        let binding = prefix
            .strip_suffix(['=', ':'])
            .map(str::trim_end)
            .map(|binding| {
                if binding.ends_with(['\'', '"', '`']) {
                    previous
                } else {
                    binding
                        .rsplit(|letter: char| {
                            !(letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-' | '$'))
                        })
                        .next()
                        .unwrap_or_default()
                }
            });
        if literal_secret(value)
            || (!value.trim().is_empty()
                && !value.contains("${")
                && binding.is_some_and(|key| {
                    sensitive_key(key) || declared.iter().any(|name| name == key)
                }))
        {
            return true;
        }
        previous = value;
    }
    false
}

fn sanitize_manifest(value: &mut Value) {
    match value {
        Value::Object(object) => {
            let secret_field = object.get("secret").and_then(Value::as_bool) == Some(true)
                || object.get("type").and_then(Value::as_str) == Some("password")
                || object
                    .get("key")
                    .and_then(Value::as_str)
                    .is_some_and(sensitive_key);
            object.retain(|key, value| {
                !(sensitive_key(key) && key != "key"
                    || secret_field && matches!(key.as_str(), "default" | "defaultValue" | "value")
                    || value.as_str().is_some_and(literal_secret))
            });
            for value in object.values_mut() {
                sanitize_manifest(value);
            }
        }
        Value::Array(values) => {
            values.retain(|value| !value.as_str().is_some_and(literal_secret));
            for value in values {
                sanitize_manifest(value);
            }
        }
        _ => {}
    }
}

fn safe_plugin(plugin: &Plugin) -> Option<Plugin> {
    let sources = format::plugin_sources(plugin).ok()?;
    let declared = format::secret_keys(&plugin.manifest);
    let known_value_in_source = declared.iter().any(|key| {
        [
            &plugin.config[key],
            &plugin.manifest[key],
            &plugin.manifest["config"][key],
        ]
        .into_iter()
        .chain(
            plugin.manifest["configFields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|field| field["key"] == key.as_str())
                .flat_map(|field| [&field["default"], &field["defaultValue"], &field["value"]]),
        )
        .filter_map(Value::as_str)
        .any(|secret| {
            !secret.is_empty()
                && sources.values().any(|source| {
                    source.contains(secret)
                        || serde_json::to_string(secret)
                            .is_ok_and(|encoded| source.contains(&encoded))
                })
        })
    });
    if known_value_in_source
        || sources
            .values()
            .any(|source| hardcoded_secret(source, &declared))
    {
        return None;
    }
    let mut sanitized = plugin.clone();
    format::strip_plugin_secrets(&mut sanitized.manifest, &mut sanitized.config);
    sanitize_manifest(&mut sanitized.manifest);
    sanitized.config = Value::Null;
    Some(sanitized)
}

fn available_path(files: &format::Files, dir: &str, stem: &str, suffix: &str) -> String {
    let stem = stem
        .chars()
        .take(100)
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let stem = stem.trim_matches(['_', '.']);
    let stem = if stem.is_empty() { "asset" } else { stem };
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let stem = if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.starts_with("COM") || device.starts_with("LPT"))
            && device.len() == 4
            && device.as_bytes()[3].is_ascii_digit()
    {
        format!("_{stem}")
    } else {
        stem.to_owned()
    };
    for index in 1.. {
        let path = if index == 1 {
            format!("{dir}/{stem}{suffix}")
        } else {
            format!("{dir}/{stem}-{index}{suffix}")
        };
        if !files.keys().any(|name| name.eq_ignore_ascii_case(&path)) {
            return path;
        }
    }
    unreachable!()
}

fn action_versions<'a>(
    head: &'a CustomAction,
    state: &'a WorkbenchState,
) -> impl Iterator<Item = &'a CustomAction> {
    std::iter::once(head).chain(
        state
            .action_history
            .iter()
            .filter(|revision| revision.id == head.id && revision.version != head.version),
    )
}

fn workflow_payload(flow: &Workflow) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(&WorkflowBundle {
        format_version: workbench::WORKFLOW_FORMAT_VERSION,
        workflows: vec![flow.clone()],
        custom_actions: Vec::new(),
    })?)
}

pub fn build(
    packages: &[InstalledPackage],
    catalog: &Catalog,
    state: &WorkbenchState,
    selection: &Selection,
) -> Result<(Vec<u8>, Report)> {
    let mut report = Report::default();
    let mut files = format::Files::new();
    let mut manifest = Manifest {
        format: FORMAT.into(),
        schema_version: 1,
        packages: Vec::new(),
        actions: Vec::new(),
        workflows: Vec::new(),
    };
    let mut expanded_packages = 0;
    let mut package_files = 0;
    for item in inventory(packages, state)
        .into_iter()
        .filter(|item| selection.contains(&item.key()))
    {
        ensure!(format::valid_id(&item.id), "备份条目 ID 不合法");
        match item.group {
            Group::Packages => {
                let package = packages
                    .iter()
                    .find(|package| package.id == item.id)
                    .context("扩展包不存在")?;
                let mut plugin_policies = BTreeMap::new();
                let plugins = catalog
                    .plugins
                    .iter()
                    .filter(|plugin| package.plugin_ids.contains(&plugin.id))
                    .filter_map(|plugin| {
                        let Some(safe) = safe_plugin(plugin) else {
                            report.skipped.push(format!(
                                "{} / {}：插件源码疑似包含硬编码凭据",
                                item.name, plugin.name
                            ));
                            return None;
                        };
                        plugin_policies.insert(
                            plugin.id.clone(),
                            PluginPolicy {
                                enabled: plugin.enabled,
                                custom_name: plugin.custom_name.clone(),
                                disabled_capabilities: plugin.disabled_capabilities.clone(),
                                disabled_sub_sources: plugin.disabled_sub_sources.clone(),
                            },
                        );
                        Some(safe)
                    })
                    .collect::<Vec<_>>();
                let heads = state
                    .custom_actions
                    .iter()
                    .filter(|action| package.contains(ManagedAssetKind::Action, &action.id))
                    .collect::<Vec<_>>();
                let actions = heads
                    .iter()
                    .flat_map(|head| action_versions(head, state).cloned())
                    .collect::<Vec<_>>();
                let workflows = state
                    .workflows
                    .iter()
                    .filter(|flow| package.contains(ManagedAssetKind::Workflow, &flow.id))
                    .cloned()
                    .collect::<Vec<_>>();
                if plugins.is_empty() && heads.is_empty() && workflows.is_empty() {
                    report
                        .skipped
                        .push(format!("{}：没有可导出的资产", item.name));
                    continue;
                }
                let update_url = package.subscription_url.clone().filter(|url| {
                    if url_has_credentials(url) {
                        report
                            .skipped
                            .push(format!("{}：订阅地址包含凭据，已省略地址", item.name));
                        false
                    } else {
                        true
                    }
                });
                let meta = PackageMeta {
                    id: package.id.clone(),
                    name: package.name.clone(),
                    version: package.version.clone(),
                    author: package.author.clone(),
                    description: package.description.clone(),
                    homepage: package.homepage.clone(),
                    update_url,
                };
                let bytes = export_mdpkg_zip(meta, &plugins, &actions, &workflows)?;
                let archive = zip::ZipArchive::new(Cursor::new(&bytes))?;
                expanded_packages += archive.decompressed_size().unwrap_or_default() as usize;
                package_files += archive.len();
                let path = available_path(&files, "packages", &item.name, ".mdpkg.zip");
                format::insert_file(&mut files, path.clone(), bytes)?;
                manifest.packages.push(PackageEntry {
                    entry: Entry { id: item.id, path },
                    policy: PackagePolicy {
                        source_kind: package.source_kind,
                        auto_update: package.auto_update,
                        interval_hours: package.interval_hours,
                        custom_name: package.custom_name.clone(),
                        plugins: plugin_policies,
                    },
                    action_heads: heads
                        .iter()
                        .map(|head| (head.id.clone(), head.version.clone()))
                        .collect(),
                });
                report.packages += 1;
                report.plugins += plugins.len();
                report.actions += heads.len();
                report.workflows += workflows.len();
            }
            Group::Actions => {
                let head = state
                    .custom_actions
                    .iter()
                    .find(|action| action.id == item.id)
                    .context("动作不存在")?;
                let mut paths = Vec::new();
                for (index, action) in action_versions(head, state).enumerate() {
                    let stem = if index == 0 {
                        item.id.clone()
                    } else {
                        format!("{}-revision-{index}", item.id)
                    };
                    let path = available_path(&files, "actions", &stem, ".mdaction.js");
                    format::insert_file(
                        &mut files,
                        path.clone(),
                        format::export_action_source(action)?,
                    )?;
                    paths.push(path);
                }
                let path = paths.remove(0);
                manifest.actions.push(ActionEntry {
                    entry: Entry { id: item.id, path },
                    revisions: paths,
                });
                report.actions += 1;
            }
            Group::Workflows => {
                let flow = state
                    .workflows
                    .iter()
                    .find(|flow| flow.id == item.id)
                    .context("流程不存在")?;
                let path = available_path(&files, "workflows", &item.id, ".mdflow.json");
                format::insert_file(&mut files, path.clone(), workflow_payload(flow)?)?;
                manifest.workflows.push(Entry { id: item.id, path });
                report.workflows += 1;
            }
        }
    }
    ensure!(
        !files.is_empty(),
        "没有可写入的资产{}",
        if report.skipped.is_empty() {
            String::new()
        } else {
            format!("（{}）", report.skipped.join("；"))
        }
    );
    format::insert_file(
        &mut files,
        MANIFEST.into(),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    ensure!(
        files.len() + package_files <= FILE_LIMIT
            && files.values().map(Vec::len).sum::<usize>() + expanded_packages <= LIMIT,
        "导出备份超过文件数量或体积上限"
    );
    let bytes = format::write_zip(files)?;
    ensure!(bytes.len() <= LIMIT, "导出备份超过体积上限");
    Ok((bytes, report))
}

pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    let directory = path.parent().context("找不到保存目录")?;
    let temporary = directory.join(format!(
        ".musicdesk-backup-{}-{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    Ok(result?)
}

fn take_file(files: &mut format::Files, path: &str, dir: &str, suffix: &str) -> Result<Vec<u8>> {
    ensure!(
        path.strip_prefix(dir)
            .is_some_and(|name| !name.contains('/') && name.ends_with(suffix)),
        "备份条目路径无效"
    );
    files.remove(path).context("备份条目缺失或重复")
}

pub async fn parse_input(input: String, installed: &[CustomAction]) -> Result<Vec<ParsedPackage>> {
    let path = Path::new(input.trim());
    if !input.contains(['\r', '\n']) && path.is_file() {
        let file = tokio::fs::File::open(path).await?;
        if file.metadata().await?.len() <= LIMIT as u64 {
            let mut bytes = Vec::new();
            file.take(LIMIT as u64 + 1).read_to_end(&mut bytes).await?;
            if let Some(groups) = try_parse(bytes, installed, true).await? {
                return Ok(groups);
            }
        }
    }
    Ok(vec![super::parse_input(input, installed).await?])
}

pub(super) async fn try_parse(
    bytes: Vec<u8>,
    installed: &[CustomAction],
    validate_plugins: bool,
) -> Result<Option<Vec<ParsedPackage>>> {
    if !format::is_zip(&bytes) {
        return Ok(None);
    }
    let archive = match zip::ZipArchive::new(Cursor::new(&bytes)) {
        Ok(archive) => archive,
        Err(_) => return Ok(None),
    };
    if !archive.file_names().any(|name| name == MANIFEST) {
        return Ok(None);
    }
    ensure!(bytes.len() <= LIMIT, "备份 ZIP 超过体积上限");
    let (mut files, mut expanded, mut count) =
        tokio::task::spawn_blocking(move || format::read_zip(bytes, LIMIT, FILE_LIMIT)).await??;
    let info: Manifest = serde_json::from_slice(&files.remove(MANIFEST).context("备份清单缺失")?)?;
    ensure!(
        info.format == FORMAT && info.schema_version == 1,
        "不支持的 MusicDesk 备份版本"
    );
    let mut groups = Vec::new();
    let mut package_ids = HashSet::new();
    for package in info.packages {
        let path = &package.entry.path;
        let bytes = take_file(&mut files, path, "packages/", ".mdpkg.zip")?;
        ensure!(
            format::is_zip(&bytes) && bytes.len() <= format::PACKAGE_SIZE_LIMIT,
            "备份扩展包无效"
        );
        let mut scan = format::Scan::default();
        scan.document(bytes, path, None, 0, true).await?;
        expanded += scan.expanded;
        count += scan.files;
        ensure!(
            expanded <= LIMIT && count <= FILE_LIMIT,
            "备份 ZIP 超过解压上限"
        );
        let mut parsed = format::finish_scan(scan, path, None, None, validate_plugins).await?;
        ensure!(
            parsed.source_kind == PackageSourceKind::MusicDeskPackage
                && parsed.package_id == package.entry.id
                && package_ids.insert(parsed.package_id.clone()),
            "备份扩展包身份无效或重复"
        );
        parsed.source_kind = package.policy.source_kind;
        for plugin in &mut parsed.plugins {
            if let Some(policy) = package.policy.plugins.get(&plugin.id) {
                plugin.enabled = policy.enabled;
                plugin.custom_name.clone_from(&policy.custom_name);
                plugin
                    .disabled_capabilities
                    .clone_from(&policy.disabled_capabilities);
                plugin
                    .disabled_sub_sources
                    .clone_from(&policy.disabled_sub_sources);
            }
        }
        parsed.restore = Some(RestoreGroup {
            policy: Some(package.policy),
            action_heads: package.action_heads,
        });
        groups.push(parsed);
    }
    if !info.actions.is_empty() {
        let mut scan = format::Scan::default();
        let mut heads = BTreeMap::new();
        for item in info.actions {
            for (index, path) in std::iter::once(item.entry.path)
                .chain(item.revisions)
                .enumerate()
            {
                let bytes = take_file(&mut files, &path, "actions/", ".mdaction.js")?;
                let action = format::read_action_source(format::text(&bytes)?)?;
                ensure!(item.entry.id == action.id, "备份动作身份不一致");
                if index == 0 {
                    ensure!(
                        heads
                            .insert(action.id.clone(), action.version.clone())
                            .is_none(),
                        "备份动作重复"
                    );
                }
                scan.actions.push(action);
            }
        }
        let mut parsed = format::finish_scan(scan, "独立动作", None, None, false).await?;
        parsed.name = "独立动作".into();
        parsed.source_kind = PackageSourceKind::LegacyAction;
        parsed.restore = Some(RestoreGroup {
            policy: None,
            action_heads: heads,
        });
        groups.push(parsed);
    }
    if !info.workflows.is_empty() {
        let mut scan = format::Scan::default();
        let mut flow_ids = HashSet::new();
        for entry in info.workflows {
            let bytes = take_file(&mut files, &entry.path, "workflows/", ".mdflow.json")?;
            let bundle: WorkflowBundle = serde_json::from_slice(&bytes)?;
            ensure!(
                bundle.format_version == workbench::WORKFLOW_FORMAT_VERSION
                    && bundle.custom_actions.is_empty()
                    && bundle.workflows.len() == 1
                    && bundle.workflows[0].id == entry.id
                    && flow_ids.insert(entry.id),
                "备份流程身份或格式无效"
            );
            scan.workflows.extend(bundle.workflows);
        }
        let mut parsed = format::finish_scan(scan, "独立流程", None, None, false).await?;
        parsed.name = "独立流程".into();
        parsed.source_kind = PackageSourceKind::LegacyWorkflow;
        parsed.restore = Some(RestoreGroup {
            policy: None,
            action_heads: BTreeMap::new(),
        });
        groups.push(parsed);
    }
    ensure!(
        !groups.is_empty() && files.is_empty(),
        "备份清单为空或存在未列出的条目"
    );
    let mut action_owners = HashSet::new();
    let mut workflow_owners = HashSet::new();
    let mut plugin_owners = HashSet::new();
    for group in &groups {
        let restore = group.restore.as_ref().context("缺少备份归属")?;
        ensure!(
            group
                .actions
                .iter()
                .all(|action| restore.action_heads.contains_key(&action.id))
                && restore.action_heads.iter().all(|(id, version)| group
                    .actions
                    .iter()
                    .any(|action| &action.id == id && &action.version == version)),
            "备份动作主修订不完整"
        );
        ensure!(
            restore
                .action_heads
                .keys()
                .all(|id| action_owners.insert(id.as_str()))
                && group
                    .workflows
                    .iter()
                    .all(|flow| workflow_owners.insert(flow.id.as_str()))
                && group
                    .plugins
                    .iter()
                    .all(|plugin| plugin_owners.insert(plugin.id.as_str())),
            "备份包含跨组重复资产"
        );
    }
    let ids = workbench::builtin_action_ids()
        .into_iter()
        .chain(action_owners)
        .chain(installed.iter().map(|action| action.id.as_str()))
        .collect();
    for flow in groups.iter().flat_map(|group| &group.workflows) {
        workbench::validate_workflow(flow, &ids)?;
    }
    Ok(Some(groups))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::{ActionImplementation, Workflow};

    fn action(id: &str) -> CustomAction {
        CustomAction {
            id: id.into(),
            name: format!("Action {id}"),
            version: "1.0.0".into(),
            description: String::new(),
            group: String::new(),
            target: Default::default(),
            license: String::new(),
            category: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            output_labels: BTreeMap::new(),
            resource_scope: Default::default(),
            concurrency_policy: Default::default(),
            idempotent: false,
            error_policy: Default::default(),
            permissions: Vec::new(),
            implementation_hash: String::new(),
            required_capabilities: None,
            code: String::new(),
            implementation: ActionImplementation::Rename {
                pattern: "{title}.mp3".into(),
            },
        }
    }

    fn workflow(id: &str) -> Workflow {
        Workflow {
            id: id.into(),
            name: format!("Workflow {id}"),
            version: "1.0.0".into(),
            ..Default::default()
        }
    }

    fn zip_files(bytes: &[u8]) -> format::Files {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut files = format::Files::new();
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut content).unwrap();
            files.insert(file.name().to_owned(), content);
        }
        files
    }

    #[test]
    fn inventory_lists_unowned_actions_and_workflows() {
        let package = InstalledPackage {
            id: "asset-package".into(),
            name: "Asset Package".into(),
            ..Default::default()
        };
        let state = WorkbenchState {
            custom_actions: vec![action("custom-action")],
            workflows: vec![workflow("custom-flow")],
            ..Default::default()
        };
        let items = inventory(std::slice::from_ref(&package), &state);
        assert!(
            items
                .iter()
                .any(|item| item.group == Group::Packages && item.id == "asset-package")
        );
        assert!(
            items
                .iter()
                .any(|item| item.group == Group::Actions && item.id == "custom-action")
        );
        assert!(
            items
                .iter()
                .any(|item| item.group == Group::Workflows && item.id == "custom-flow")
        );
        assert_eq!(Group::ALL.len(), 3);
    }

    #[test]
    fn safe_plugin_removes_config_secrets_from_exportable_plugin() {
        let plugin = Plugin {
            id: "secret-plugin".into(),
            name: "Secret Plugin".into(),
            custom_name: None,
            version: "1.0.0".into(),
            kind: crate::plugins::Kind::Lx,
            enabled: true,
            capabilities: Vec::new(),
            disabled_capabilities: Vec::new(),
            disabled_sub_sources: Vec::new(),
            sources: Value::Null,
            config: serde_json::json!({"apiKey": "sk-test-secret-key-12345", "region": "test"}),
            manifest: serde_json::json!({"configFields": [{"key":"apiKey", "type":"password"}]}),
            script: "exports.search = async () => []".into(),
            subscription: None,
            auto_update: false,
            interval_hours: 24,
            checked_at: 0,
            updated_at: 0,
            last_error: None,
            package_id: "pkg".into(),
            package_name: "Package".into(),
        };
        let safe = safe_plugin(&plugin).unwrap();
        assert_eq!(safe.config, Value::Null);
        assert!(
            !serde_json::to_string(&safe)
                .unwrap()
                .contains("sk-test-secret-key-12345")
        );
        assert!(
            safe_plugin(&Plugin {
                script: "const apiKey = \"sk-test-secret-key-12345\"".into(),
                ..plugin.clone()
            })
            .is_none()
        );

        let package = InstalledPackage {
            id: "secret-package".into(),
            name: "Secret Package".into(),
            plugin_ids: vec![plugin.id.clone()],
            ..Default::default()
        };
        let catalog = Catalog {
            plugins: vec![plugin],
            ..Default::default()
        };
        let selection = Selection::from([(Group::Packages, "secret-package".into())]);
        let (archive, _) =
            build(&[package], &catalog, &WorkbenchState::default(), &selection).unwrap();
        assert!(
            !archive
                .windows(b"sk-test-secret-key-12345".len())
                .any(|bytes| bytes == b"sk-test-secret-key-12345")
        );
    }

    #[test]
    fn build_selection_round_trips_only_selected_assets() {
        let state = WorkbenchState {
            custom_actions: vec![action("selected-action"), action("omitted-action")],
            workflows: vec![workflow("selected-flow"), workflow("omitted-flow")],
            ..Default::default()
        };
        let mut selection = Selection::new();
        selection.insert((Group::Actions, "selected-action".into()));
        selection.insert((Group::Workflows, "selected-flow".into()));
        let (bytes, report) = build(&[], &Catalog::default(), &state, &selection).unwrap();
        assert_eq!((report.actions, report.workflows), (1, 1));
        let files = zip_files(&bytes);
        let manifest: Manifest = serde_json::from_slice(&files[MANIFEST]).unwrap();
        assert_eq!(manifest.actions.len(), 1);
        assert_eq!(manifest.actions[0].entry.id, "selected-action");
        assert_eq!(manifest.workflows.len(), 1);
        assert_eq!(manifest.workflows[0].id, "selected-flow");
        assert!(build(&[], &Catalog::default(), &state, &Selection::new()).is_err());

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let parsed = runtime
            .block_on(try_parse(bytes, &[], false))
            .unwrap()
            .unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(parsed.iter().any(|group| {
            group
                .actions
                .iter()
                .any(|item| item.id == "selected-action")
        }));
        assert!(parsed.iter().any(|group| {
            group
                .workflows
                .iter()
                .any(|item| item.id == "selected-flow")
        }));
    }
}
