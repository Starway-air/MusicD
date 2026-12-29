use super::format::{PackageSourceKind, ParsedPackage, parse_scoped_input};
use crate::{
    plugins::{self, Catalog, Kind, Plugin, install},
    settings::settings_path,
    version::requires_override,
    workbench::{self, CustomAction, WorkbenchState, Workflow},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ManagedAssetKind {
    Plugin,
    Action,
    Workflow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedAssetRecord {
    pub id: String,
    pub version: String,
    pub installed_hash: String,
    #[serde(default)]
    pub upstream_removed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdateConflict {
    pub asset_kind: ManagedAssetKind,
    pub asset_id: String,
    pub asset_name: String,
    pub installed_version: String,
    pub incoming_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledPackage {
    pub id: String,
    pub name: String,
    pub custom_name: Option<String>,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub source_kind: PackageSourceKind,
    pub subscription_url: Option<String>,
    pub auto_update: bool,
    pub interval_hours: u64,
    pub checked_at: u64,
    pub updated_at: u64,
    pub last_error: Option<String>,
    pub plugin_ids: Vec<String>,
    pub actions: Vec<ManagedAssetRecord>,
    pub workflows: Vec<ManagedAssetRecord>,
    pub removed_upstream_plugins: Vec<String>,
    pub pending_local_conflicts: Vec<PendingUpdateConflict>,
}

impl Default for InstalledPackage {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            custom_name: None,
            version: "1.0.0".into(),
            author: String::new(),
            description: String::new(),
            homepage: String::new(),
            source_kind: PackageSourceKind::default(),
            subscription_url: None,
            auto_update: false,
            interval_hours: 24,
            checked_at: 0,
            updated_at: 0,
            last_error: None,
            plugin_ids: Vec::new(),
            actions: Vec::new(),
            workflows: Vec::new(),
            removed_upstream_plugins: Vec::new(),
            pending_local_conflicts: Vec::new(),
        }
    }
}

impl InstalledPackage {
    fn upstream_removed_count(&self) -> usize {
        self.removed_upstream_plugins.len()
            + self
                .actions
                .iter()
                .chain(&self.workflows)
                .filter(|asset| asset.upstream_removed)
                .count()
    }

    pub fn attention_count(&self) -> usize {
        self.pending_local_conflicts.len()
            + self.upstream_removed_count()
            + usize::from(self.subscription_url.is_some() && self.last_error.is_some())
    }

    fn is_single_plugin(&self) -> bool {
        self.plugin_ids.len() == 1 && self.actions.is_empty() && self.workflows.is_empty()
    }

    pub fn display_name(&self) -> &str {
        self.custom_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.name)
    }

    pub(super) fn contains(&self, kind: ManagedAssetKind, id: &str) -> bool {
        match kind {
            ManagedAssetKind::Plugin => self.plugin_ids.iter().any(|entry| entry == id),
            ManagedAssetKind::Action => self.actions.iter().any(|entry| entry.id == id),
            ManagedAssetKind::Workflow => self.workflows.iter().any(|entry| entry.id == id),
        }
    }

    fn forget(&mut self, kind: ManagedAssetKind, id: &str) {
        match kind {
            ManagedAssetKind::Plugin => {
                self.plugin_ids.retain(|entry| entry != id);
                self.removed_upstream_plugins.retain(|entry| entry != id);
            }
            ManagedAssetKind::Action => self.actions.retain(|entry| entry.id != id),
            ManagedAssetKind::Workflow => self.workflows.retain(|entry| entry.id != id),
        }
        self.pending_local_conflicts
            .retain(|conflict| conflict.asset_kind != kind || conflict.asset_id != id);
    }

    fn empty(&self) -> bool {
        self.subscription_url.is_none()
            && self.plugin_ids.is_empty()
            && self.actions.is_empty()
            && self.workflows.is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageRegistry {
    pub packages: BTreeMap<String, InstalledPackage>,
    #[serde(skip)]
    sync_tokens: BTreeMap<String, u64>,
    #[serde(skip)]
    read_error: Option<String>,
}

static REGISTRY: OnceLock<Mutex<PackageRegistry>> = OnceLock::new();
static NEXT_SYNC: AtomicU64 = AtomicU64::new(1);

fn registry_path() -> PathBuf {
    settings_path().with_file_name("packages.json")
}

pub fn load_registry_at(path: &Path) -> Result<PackageRegistry> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("扩展包注册表格式无效"),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(PackageRegistry::default()),
        Err(error) => Err(error).context("读取扩展包注册表失败"),
    }
}

pub fn save_registry_at(path: &Path, registry: &PackageRegistry) -> Result<()> {
    ensure!(
        registry.read_error.is_none(),
        "扩展包注册表读取失败：{}",
        registry.read_error.as_deref().unwrap_or_default()
    );
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(registry)?)?;
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(temporary);
        return Err(error).context("保存扩展包注册表失败");
    }
    Ok(())
}

fn registry() -> &'static Mutex<PackageRegistry> {
    REGISTRY.get_or_init(|| {
        Mutex::new(
            load_registry_at(&registry_path()).unwrap_or_else(|error| PackageRegistry {
                read_error: Some(format!("{error:#}")),
                ..Default::default()
            }),
        )
    })
}

fn lock(registry: &Mutex<PackageRegistry>) -> std::sync::MutexGuard<'_, PackageRegistry> {
    registry.lock().unwrap_or_else(|error| error.into_inner())
}

fn hash_content<T: Serialize>(item: &T, ignore: &[&str]) -> String {
    fn sort(value: &mut Value) {
        match value {
            Value::Object(object) => {
                let entries = std::mem::take(object)
                    .into_iter()
                    .collect::<BTreeMap<_, _>>();
                for (key, mut child) in entries {
                    sort(&mut child);
                    object.insert(key, child);
                }
            }
            Value::Array(values) => values.iter_mut().for_each(sort),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(item).expect("扩展资产必须可序列化");
    if let Some(object) = value.as_object_mut() {
        for key in ignore {
            object.remove(*key);
        }
    }
    sort(&mut value);
    hex::encode(Sha256::digest(
        serde_json::to_vec(&value).expect("JSON 必须可序列化"),
    ))
}

pub fn action_content_hash(action: &CustomAction) -> String {
    hash_content(action, &["implementation_hash", "group", "version"])
}

pub fn workflow_content_hash(workflow: &Workflow) -> String {
    hash_content(workflow, &["enabled", "version"])
}

pub fn is_action_locally_modified(package: &InstalledPackage, action: &CustomAction) -> bool {
    package.actions.iter().any(|record| {
        record.id == action.id
            && (record.version != action.version
                || record.installed_hash != action_content_hash(action))
    })
}

pub fn is_workflow_locally_modified(package: &InstalledPackage, workflow: &Workflow) -> bool {
    package.workflows.iter().any(|record| {
        record.id == workflow.id
            && (record.version != workflow.version
                || record.installed_hash != workflow_content_hash(workflow))
    })
}

impl PackageRegistry {
    fn owner(&self, kind: ManagedAssetKind, id: &str) -> Option<&InstalledPackage> {
        self.packages
            .values()
            .find(|package| package.contains(kind, id))
    }

    fn claim(&mut self, package_id: &str, kind: ManagedAssetKind, id: &str) {
        for package in self
            .packages
            .values_mut()
            .filter(|package| package.id != package_id)
        {
            package.forget(kind, id);
        }
    }

    fn prune(&mut self) {
        self.packages.retain(|_, package| !package.empty());
        self.sync_tokens
            .retain(|id, _| self.packages.contains_key(id));
    }

    fn migrate_catalog(&mut self, catalog: &Catalog) {
        let known: HashSet<_> = self
            .packages
            .values()
            .flat_map(|package| package.plugin_ids.iter().cloned())
            .collect();
        for plugin in &catalog.plugins {
            if known.contains(&plugin.id) {
                continue;
            }
            let id = plugin.group_key();
            let package = self
                .packages
                .entry(id.clone())
                .or_insert_with(|| InstalledPackage {
                    id,
                    name: plugin.group_name(),
                    version: plugin.version.clone(),
                    author: manifest_string(plugin, "author"),
                    description: manifest_string(plugin, "description"),
                    homepage: manifest_string(plugin, "homepage"),
                    source_kind: if plugin.kind == Kind::Lx {
                        PackageSourceKind::LxScript
                    } else if plugin.kind == Kind::FoliumSource {
                        PackageSourceKind::FoliumSource
                    } else {
                        PackageSourceKind::LyricoBundle
                    },
                    subscription_url: plugin.subscription.clone(),
                    auto_update: plugin.auto_update,
                    interval_hours: plugin.interval_hours.clamp(1, 8760),
                    checked_at: plugin.checked_at,
                    updated_at: plugin.updated_at,
                    last_error: plugin.last_error.clone(),
                    ..Default::default()
                });
            if !package.plugin_ids.contains(&plugin.id) {
                package.plugin_ids.push(plugin.id.clone());
            }
        }
    }
}

fn manifest_string(plugin: &Plugin, name: &str) -> String {
    plugin.manifest[name]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn owner(kind: ManagedAssetKind, id: &str) -> Option<(String, String)> {
    if kind == ManagedAssetKind::Plugin {
        sync_from_catalog(&plugins::summaries());
    }
    lock(registry())
        .owner(kind, id)
        .map(|package| (package.id.clone(), package.display_name().to_owned()))
}

pub fn owner_of_action(action_id: &str) -> Option<(String, String)> {
    owner(ManagedAssetKind::Action, action_id)
}

pub fn owner_of_workflow(workflow_id: &str) -> Option<(String, String)> {
    owner(ManagedAssetKind::Workflow, workflow_id)
}

pub fn owner_of_plugin(plugin_id: &str) -> Option<(String, String)> {
    owner(ManagedAssetKind::Plugin, plugin_id)
}

fn migrate(state: &mut PackageRegistry, path: &Path, catalog: &Catalog) -> Result<()> {
    let mut next = state.clone();
    next.migrate_catalog(catalog);
    if next.packages != state.packages {
        save_registry_at(path, &next)?;
        *state = next;
    }
    Ok(())
}

pub fn sync_from_catalog(catalog: &Catalog) -> Vec<InstalledPackage> {
    let mut state = lock(registry());
    if migrate(&mut state, &registry_path(), catalog).is_err() {
        let mut snapshot = state.clone();
        snapshot.migrate_catalog(catalog);
        return snapshot.packages.into_values().collect();
    }
    state.packages.values().cloned().collect()
}

pub(super) fn market_versions() -> std::collections::HashMap<String, (String, bool)> {
    lock(registry())
        .packages
        .values()
        .map(|p| {
            (
                p.id.clone(),
                (p.version.clone(), p.subscription_url.is_some()),
            )
        })
        .collect()
}

pub(super) fn registered_packages(catalog: &Catalog) -> Vec<InstalledPackage> {
    let mut snapshot = lock(registry()).clone();
    snapshot.migrate_catalog(catalog);
    snapshot.packages.into_values().collect()
}

#[derive(Clone, Debug)]
pub struct PackageOverview {
    pub package: InstalledPackage,
    pub download_plugin_count: usize,
    pub meta_plugin_count: usize,
    pub action_count: usize,
    pub workflow_count: usize,
    pub modified_count: usize,
    pub upstream_removed_count: usize,
    pub conflict_count: usize,
    pub plugin_ids: Vec<String>,
    pub action_ids: Vec<String>,
    pub workflow_ids: Vec<String>,
}

fn download_plugin(plugin: &Plugin) -> bool {
    plugin.kind == Kind::Lx
        || plugin
            .capabilities
            .iter()
            .any(|capability| capability == "musicUrl")
}

pub fn list_packages(catalog: &Catalog, workbench: &WorkbenchState) -> Vec<PackageOverview> {
    sync_from_catalog(catalog)
        .into_iter()
        .map(|package| {
            let plugins: Vec<_> = catalog
                .plugins
                .iter()
                .filter(|plugin| package.contains(ManagedAssetKind::Plugin, &plugin.id))
                .collect();
            let actions: Vec<_> = workbench
                .custom_actions
                .iter()
                .filter(|action| package.contains(ManagedAssetKind::Action, &action.id))
                .collect();
            let workflows: Vec<_> = workbench
                .workflows
                .iter()
                .filter(|flow| package.contains(ManagedAssetKind::Workflow, &flow.id))
                .collect();
            let download_plugin_count = plugins
                .iter()
                .filter(|plugin| download_plugin(plugin))
                .count();
            PackageOverview {
                download_plugin_count,
                meta_plugin_count: plugins.len() - download_plugin_count,
                action_count: actions.len(),
                workflow_count: workflows.len(),
                modified_count: actions
                    .iter()
                    .filter(|action| is_action_locally_modified(&package, action))
                    .count()
                    + workflows
                        .iter()
                        .filter(|flow| is_workflow_locally_modified(&package, flow))
                        .count(),
                upstream_removed_count: package.upstream_removed_count(),
                conflict_count: package.pending_local_conflicts.len(),
                plugin_ids: plugins.iter().map(|plugin| plugin.id.clone()).collect(),
                action_ids: actions.iter().map(|action| action.id.clone()).collect(),
                workflow_ids: workflows.iter().map(|flow| flow.id.clone()).collect(),
                package,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportItemKind {
    DownloadPlugin,
    MetaPlugin,
    Action,
    Workflow,
}

impl ImportItemKind {
    fn asset(self) -> ManagedAssetKind {
        match self {
            Self::DownloadPlugin | Self::MetaPlugin => ManagedAssetKind::Plugin,
            Self::Action => ManagedAssetKind::Action,
            Self::Workflow => ManagedAssetKind::Workflow,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportItemStatus {
    New,
    Upgrade,
    Unchanged,
    VersionConflict,
    LocallyModified,
    CrossPackageOwner {
        owner_id: String,
        owner_name: String,
    },
}

#[derive(Clone, Debug)]
pub struct ImportItemPreview {
    pub kind: ImportItemKind,
    pub id: String,
    pub name: String,
    pub summary: String,
    pub incoming_version: String,
    pub installed_version: Option<String>,
    pub status: ImportItemStatus,
    pub permissions: Vec<String>,
    pub default_selected: bool,
}

#[derive(Clone, Debug)]
pub struct ImportPreview {
    pub parsed: ParsedPackage,
    pub items: Vec<ImportItemPreview>,
    pub has_conflicts: bool,
    pub has_cross_package_conflicts: bool,
    pub permissions_summary: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportOptions {
    pub selected_plugins: HashSet<String>,
    pub selected_actions: HashSet<String>,
    pub selected_workflows: HashSet<String>,
    pub allow_override: bool,
    pub allow_takeover: bool,
    pub preserve_action_groups: bool,
    pub enable_auto_update: bool,
}

impl ImportOptions {
    pub fn default_from_preview(preview: &ImportPreview) -> Self {
        let mut options = Self {
            preserve_action_groups: true,
            enable_auto_update: preview.parsed.subscription_url.is_some()
                && preview
                    .parsed
                    .restore
                    .as_ref()
                    .and_then(|group| group.policy.as_ref())
                    .is_none_or(|policy| policy.auto_update),
            ..Default::default()
        };
        for item in preview.items.iter().filter(|item| item.default_selected) {
            match item.kind.asset() {
                ManagedAssetKind::Plugin => &mut options.selected_plugins,
                ManagedAssetKind::Action => &mut options.selected_actions,
                ManagedAssetKind::Workflow => &mut options.selected_workflows,
            }
            .insert(item.id.clone());
        }
        options
    }

    fn selected(&self, item: &ImportItemPreview) -> bool {
        match item.kind.asset() {
            ManagedAssetKind::Plugin => &self.selected_plugins,
            ManagedAssetKind::Action => &self.selected_actions,
            ManagedAssetKind::Workflow => &self.selected_workflows,
        }
        .contains(&item.id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ImportOutcome {
    pub package_id: String,
    pub package_name: String,
    pub installed_plugins: usize,
    pub installed_actions: usize,
    pub installed_workflows: usize,
    pub skipped_unchanged: usize,
}

fn action_heads(actions: &[CustomAction]) -> BTreeMap<&str, &CustomAction> {
    let mut heads: BTreeMap<&str, &CustomAction> = BTreeMap::new();
    for action in actions {
        let head = heads.entry(&action.id).or_insert(action);
        if !requires_override(&action.version, &head.version, true) {
            *head = action;
        }
    }
    heads
}

fn compare_asset(
    incoming: &str,
    installed: Option<&str>,
    same: bool,
    dirty: bool,
) -> ImportItemStatus {
    match installed {
        None => ImportItemStatus::New,
        Some(_) if same => ImportItemStatus::Unchanged,
        Some(_) if dirty => ImportItemStatus::LocallyModified,
        Some(installed) if !requires_override(incoming, installed, true) => {
            ImportItemStatus::Upgrade
        }
        Some(_) => ImportItemStatus::VersionConflict,
    }
}

fn unversioned_subscription(plugins: &[Plugin], installed: &Catalog, id: &str) -> bool {
    !plugins
        .iter()
        .chain(&installed.plugins)
        .any(|p| p.id == id && p.kind == Kind::Lyrico && p.manifest["versionCode"].is_u64())
}

fn legacy_plugin_package(kind: PackageSourceKind) -> bool {
    matches!(
        kind,
        PackageSourceKind::LxScript
            | PackageSourceKind::LyricoBundle
            | PackageSourceKind::FoliumSource
    )
}

fn asset_status(
    state: &PackageRegistry,
    package_id: &str,
    kind: ManagedAssetKind,
    id: &str,
    status: ImportItemStatus,
) -> ImportItemStatus {
    match state.owner(kind, id) {
        Some(owner) if owner.id != package_id => ImportItemStatus::CrossPackageOwner {
            owner_id: owner.id.clone(),
            owner_name: owner.display_name().to_owned(),
        },
        _ => status,
    }
}

fn legacy_identity(parsed: &mut ParsedPackage, state: &PackageRegistry) {
    if parsed.restore.is_some()
        || !matches!(
            parsed.source_kind,
            PackageSourceKind::LxScript
                | PackageSourceKind::FoliumSource
                | PackageSourceKind::LyricoBundle
                | PackageSourceKind::MixedZip
        )
        || state.packages.contains_key(&parsed.package_id)
        || parsed.plugins.is_empty()
    {
        return;
    }
    let mut matches = state.packages.values().filter(|package| {
        let url_matches = match (&parsed.subscription_url, &package.subscription_url) {
            (Some(incoming), Some(old)) => incoming == &install::normalize_url_pub(old),
            _ => false,
        };
        url_matches
            && parsed
                .plugins
                .iter()
                .any(|plugin| package.plugin_ids.contains(&plugin.id))
    });
    if let Some(package) = matches.next()
        && matches.next().is_none()
    {
        parsed.package_id.clone_from(&package.id);
    }
}

pub fn build_import_preview(
    mut parsed: ParsedPackage,
    catalog: &Catalog,
    workbench: &WorkbenchState,
) -> ImportPreview {
    let mut state = lock(registry()).clone();
    state.migrate_catalog(catalog);
    legacy_identity(&mut parsed, &state);
    preview_for(parsed, catalog, workbench, &state)
}

fn preview_for(
    parsed: ParsedPackage,
    catalog: &Catalog,
    workbench: &WorkbenchState,
    state: &PackageRegistry,
) -> ImportPreview {
    let mut items = Vec::new();
    let independent = parsed
        .restore
        .as_ref()
        .is_some_and(|group| group.policy.is_none());
    let package_id = if independent { "" } else { &parsed.package_id };
    let mut push = |kind: ImportItemKind,
                    id: &str,
                    name: &str,
                    summary: String,
                    version: &str,
                    installed: Option<&str>,
                    status,
                    permissions| {
        let status = asset_status(state, package_id, kind.asset(), id, status);
        let default_selected = matches!(
            status,
            ImportItemStatus::New | ImportItemStatus::Upgrade | ImportItemStatus::Unchanged
        );
        items.push(ImportItemPreview {
            kind,
            id: id.into(),
            name: name.into(),
            summary,
            incoming_version: version.into(),
            installed_version: installed.map(str::to_owned),
            status,
            permissions,
            default_selected,
        });
    };
    for plugin in &parsed.plugins {
        let current = catalog
            .plugins
            .iter()
            .find(|current| current.id == plugin.id);
        let version = current.map(|current| current.version.as_str());
        let same = current.is_some_and(|current| install::same_plugin_content_pub(plugin, current));
        let kind = if download_plugin(plugin) {
            ImportItemKind::DownloadPlugin
        } else {
            ImportItemKind::MetaPlugin
        };
        push(
            kind,
            &plugin.id,
            &plugin.name,
            manifest_string(plugin, "description"),
            &plugin.version,
            version,
            match current.and_then(|old| plugins::lyrico::code_order(plugin, old)) {
                Some(_) if same => ImportItemStatus::Unchanged,
                Some(order) if order.is_gt() => ImportItemStatus::Upgrade,
                Some(_) => ImportItemStatus::VersionConflict,
                None => compare_asset(&plugin.version, version, same, false),
            },
            plugin.capabilities.clone(),
        );
    }
    let action_heads = if let Some(restore) = &parsed.restore {
        parsed
            .actions
            .iter()
            .filter(|action| restore.action_heads.get(&action.id) == Some(&action.version))
            .map(|action| (action.id.as_str(), action))
            .collect()
    } else {
        action_heads(&parsed.actions)
    };
    for action in action_heads.values() {
        let current = workbench
            .custom_actions
            .iter()
            .find(|current| current.id == action.id);
        let version = current.map(|current| current.version.as_str());
        let same = current.is_some_and(|current| {
            current.version == action.version
                && action_content_hash(current) == action_content_hash(action)
        });
        let dirty = current
            .zip(state.owner(ManagedAssetKind::Action, &action.id))
            .is_some_and(|(current, owner)| is_action_locally_modified(owner, current));
        let history_conflict = parsed
            .actions
            .iter()
            .filter(|incoming| incoming.id == action.id)
            .any(|incoming| {
                workbench
                    .action_history
                    .iter()
                    .chain(&workbench.custom_actions)
                    .any(|old| {
                        old.id == incoming.id
                            && old.version == incoming.version
                            && action_content_hash(old) != action_content_hash(incoming)
                    })
            });
        let missing_revision = parsed
            .actions
            .iter()
            .filter(|incoming| incoming.id == action.id && incoming.version != action.version)
            .any(|incoming| {
                !workbench
                    .action_history
                    .iter()
                    .chain(&workbench.custom_actions)
                    .any(|old| old.id == incoming.id && old.version == incoming.version)
            });
        let mut status = compare_asset(&action.version, version, same, dirty);
        if history_conflict && status != ImportItemStatus::LocallyModified {
            status = ImportItemStatus::VersionConflict;
        }
        if missing_revision && status == ImportItemStatus::Unchanged {
            status = ImportItemStatus::Upgrade;
        }
        let permissions = parsed
            .actions
            .iter()
            .filter(|incoming| incoming.id == action.id)
            .flat_map(|incoming| {
                incoming
                    .permissions
                    .iter()
                    .filter_map(|permission| {
                        serde_json::to_value(permission)
                            .ok()?
                            .as_str()
                            .map(str::to_owned)
                    })
                    .chain(incoming.required_capabilities.iter().flatten().cloned())
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        push(
            ImportItemKind::Action,
            &action.id,
            &action.name,
            action.description.clone(),
            &action.version,
            version,
            status,
            permissions,
        );
    }
    for flow in &parsed.workflows {
        let current = workbench
            .workflows
            .iter()
            .find(|current| current.id == flow.id);
        let version = current.map(|current| current.version.as_str());
        let same = current.is_some_and(|current| {
            current.version == flow.version
                && comparable_flow_hash(current, workbench) == comparable_flow_hash(flow, workbench)
        });
        let dirty = current
            .zip(state.owner(ManagedAssetKind::Workflow, &flow.id))
            .is_some_and(|(current, owner)| is_workflow_locally_modified(owner, current));
        push(
            ImportItemKind::Workflow,
            &flow.id,
            &flow.name,
            format!("{} 个步骤", flow.steps.len()),
            &flow.version,
            version,
            compare_asset(&flow.version, version, same, dirty),
            Vec::new(),
        );
    }
    let has_cross_package_conflicts = items
        .iter()
        .any(|item| matches!(item.status, ImportItemStatus::CrossPackageOwner { .. }));
    let has_conflicts = items.iter().any(|item| !item.default_selected);
    let permissions_summary = items
        .iter()
        .flat_map(|item| item.permissions.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    ImportPreview {
        parsed,
        items,
        has_conflicts,
        has_cross_package_conflicts,
        permissions_summary,
    }
}

fn comparable_flow_hash(flow: &Workflow, workbench: &WorkbenchState) -> String {
    let mut flow = flow.clone();
    for step in &mut flow.steps {
        if !step.action_version.is_empty() {
            continue;
        }
        if let Some(action) = workbench
            .custom_actions
            .iter()
            .find(|action| action.id == step.action_id)
        {
            step.action_version.clone_from(&action.version);
        } else if workbench::builtin_action_ids().contains(&step.action_id.as_str())
            && let Some(action) = WorkbenchState::default()
                .revisions()
                .into_iter()
                .find(|action| action.id == step.action_id)
        {
            step.action_version = action.version;
        }
    }
    workflow_content_hash(&flow)
}

enum Stores<'a> {
    Live,
    #[cfg(test)]
    Isolated(&'a TestStores),
    #[cfg(not(test))]
    _Lifetime(std::marker::PhantomData<&'a ()>),
}

#[cfg(test)]
struct TestStores {
    registry_path: PathBuf,
    registry: Mutex<PackageRegistry>,
    catalog: Mutex<Catalog>,
    workbench_path: PathBuf,
}

impl Stores<'_> {
    fn registry(&self) -> &Mutex<PackageRegistry> {
        match self {
            Self::Live => registry(),
            #[cfg(test)]
            Self::Isolated(stores) => &stores.registry,
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        }
    }

    fn path(&self) -> PathBuf {
        match self {
            Self::Live => registry_path(),
            #[cfg(test)]
            Self::Isolated(stores) => stores.registry_path.clone(),
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        }
    }

    fn catalog(&self) -> Catalog {
        match self {
            Self::Live => plugins::catalog(),
            #[cfg(test)]
            Self::Isolated(stores) => stores.catalog.lock().unwrap().clone(),
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        }
    }

    fn change_catalog(&self, change: impl FnOnce(&mut Catalog) -> Result<()>) -> Result<()> {
        match self {
            Self::Live => plugins::change_catalog(change),
            #[cfg(test)]
            Self::Isolated(stores) => {
                let mut catalog = stores.catalog.lock().unwrap();
                let mut next = catalog.clone();
                change(&mut next)?;
                ensure!(next.plugins.len() <= 64, "最多安装 64 个来源");
                next.version = 1;
                *catalog = next;
                Ok(())
            }
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        }
    }

    fn load_workbench(&self) -> Result<WorkbenchState> {
        let state = match self {
            Self::Live => workbench::load_state(),
            #[cfg(test)]
            Self::Isolated(stores) => workbench::load_state_at(&stores.workbench_path)?,
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        };
        ensure!(
            state.storage_error.is_none(),
            "工作台读取失败：{}",
            state.storage_error.as_deref().unwrap_or_default()
        );
        Ok(state)
    }

    fn save_workbench(&self, state: &mut WorkbenchState) -> Result<()> {
        match self {
            Self::Live => workbench::save_state(state),
            #[cfg(test)]
            Self::Isolated(stores) => workbench::save_state_at(&stores.workbench_path, state),
            #[cfg(not(test))]
            Self::_Lifetime(_) => unreachable!(),
        }
    }

    fn delete_credentials(&self, ids: &[String]) -> Result<()> {
        #[cfg(test)]
        if matches!(self, Self::Isolated(_)) {
            return Ok(());
        }
        let failed = ids
            .iter()
            .filter(|id| {
                match plugins::credential_entry(id).and_then(|entry| entry.delete_credential()) {
                    Ok(()) | Err(keyring::Error::NoEntry) => false,
                    Err(_) => true,
                }
            })
            .cloned()
            .collect::<Vec<_>>();
        ensure!(
            failed.is_empty(),
            "扩展已移除，但以下插件的系统凭据未能清理：{}",
            failed.join("、")
        );
        Ok(())
    }
}

fn publish<T>(
    stores: &Stores<'_>,
    state: &mut PackageRegistry,
    workbench: &mut WorkbenchState,
    change: impl FnOnce(&mut PackageRegistry, &mut Catalog, &mut WorkbenchState) -> Result<T>,
) -> Result<T> {
    ensure!(
        state.read_error.is_none(),
        "扩展包注册表读取失败：{}",
        state.read_error.as_deref().unwrap_or_default()
    );
    let backup = workbench.clone();
    let mut next_workbench = backup.clone();
    let mut next_state = state.clone();
    let mut previous_catalog = None;
    let mut catalog_written = None;
    let mut workbench_written = false;
    let mut output = None;
    let path = stores.path();
    let result = stores.change_catalog(|catalog| {
        let before = serde_json::to_vec(catalog)?;
        next_state.migrate_catalog(catalog);
        output = Some(change(&mut next_state, catalog, &mut next_workbench)?);
        if next_workbench != backup {
            stores.save_workbench(&mut next_workbench)?;
            workbench_written = true;
        }
        previous_catalog = Some(before);
        let mut expected = catalog.clone();
        expected.version = 1;
        catalog_written = Some(serde_json::to_vec(&expected)?);
        Ok(())
    });
    let catalog_committed = result.is_ok();
    let result = result.and_then(|()| {
        if state.packages != next_state.packages {
            save_registry_at(&path, &next_state)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        let mut rollback_errors = Vec::new();
        if catalog_committed
            && let (Some(previous), Some(expected)) = (previous_catalog, catalog_written)
            && let Err(rollback) = stores.change_catalog(|catalog| {
                ensure!(
                    serde_json::to_vec(catalog)? == expected,
                    "来源目录已被其他操作修改"
                );
                *catalog = serde_json::from_slice(&previous)?;
                Ok(())
            })
        {
            rollback_errors.push(format!("来源回滚失败：{rollback:#}"));
        }
        if workbench_written {
            let mut rollback = backup;
            rollback.generation = next_workbench.generation;
            match stores.save_workbench(&mut rollback) {
                Ok(()) => *workbench = rollback,
                Err(error) => rollback_errors.push(format!("工作台回滚失败：{error:#}")),
            }
        }
        if rollback_errors.is_empty() {
            return Err(error);
        }
        bail!("{error:#}；{}", rollback_errors.join("；"));
    }
    *state = next_state;
    *workbench = next_workbench;
    output.context("扩展包提交未产生结果")
}

fn record(id: &str, version: &str, installed_hash: String) -> ManagedAssetRecord {
    ManagedAssetRecord {
        id: id.into(),
        version: version.into(),
        installed_hash,
        upstream_removed: false,
    }
}

fn upsert_record(records: &mut Vec<ManagedAssetRecord>, incoming: ManagedAssetRecord) {
    if let Some(record) = records.iter_mut().find(|record| record.id == incoming.id) {
        *record = incoming;
    } else {
        records.push(incoming);
    }
}

fn pin_flow(flow: &mut Workflow, revisions: &[CustomAction]) {
    for step in &mut flow.steps {
        if step.action_version.is_empty()
            && let Some(action) = workbench::resolve_action(step, revisions)
        {
            step.action_version.clone_from(&action.version);
        }
    }
}

fn install_assets(
    state: &mut PackageRegistry,
    catalog: &mut Catalog,
    workbench: &mut WorkbenchState,
    preview: ImportPreview,
    options: &ImportOptions,
    sync: bool,
) -> Result<ImportOutcome> {
    let parsed = preview.parsed;
    let backup = parsed.restore.as_ref();
    let policy = backup.and_then(|group| group.policy.as_ref());
    let independent = backup.is_some() && policy.is_none();
    let now = plugins::now();
    let mut package = state
        .packages
        .get(&parsed.package_id)
        .cloned()
        .unwrap_or_else(|| InstalledPackage {
            id: parsed.package_id.clone(),
            checked_at: now,
            updated_at: now,
            ..Default::default()
        });
    let legacy_plugin_update = sync && legacy_plugin_package(package.source_kind);
    let mut outcome = ImportOutcome {
        package_id: parsed.package_id.clone(),
        package_name: parsed.name.clone(),
        ..Default::default()
    };
    let mut selected = preview
        .items
        .into_iter()
        .filter(|item| options.selected(item))
        .peekable();
    if selected.peek().is_none() && !sync {
        return Ok(outcome);
    }
    package.name = parsed.name;
    package.version = parsed.version;
    package.author = parsed.author;
    package.description = parsed.description;
    package.homepage = parsed.homepage;
    package.source_kind = parsed.source_kind;
    if let Some(policy) = policy {
        package.custom_name.clone_from(&policy.custom_name);
        package.interval_hours = policy.interval_hours.clamp(1, 8760);
    }
    if !sync {
        package.subscription_url = parsed.subscription_url;
        package.auto_update = package.subscription_url.is_some() && options.enable_auto_update;
        state.sync_tokens.remove(&package.id);
    }
    let mut items = selected.collect::<Vec<_>>();
    items.sort_by_key(|item| match item.kind.asset() {
        ManagedAssetKind::Plugin => 0,
        ManagedAssetKind::Action => 1,
        ManagedAssetKind::Workflow => 2,
    });
    for item in items {
        let kind = item.kind.asset();
        let unchanged = item.status == ImportItemStatus::Unchanged;
        match &item.status {
            ImportItemStatus::VersionConflict | ImportItemStatus::LocallyModified => {
                ensure!(
                    options.allow_override
                        || kind == ManagedAssetKind::Plugin
                            && legacy_plugin_update
                            && unversioned_subscription(&parsed.plugins, catalog, &item.id),
                    "「{}」需要确认覆盖",
                    item.name
                );
            }
            ImportItemStatus::CrossPackageOwner { owner_name, .. } => {
                ensure!(
                    options.allow_takeover,
                    "「{}」属于扩展包「{}」",
                    item.name,
                    owner_name
                );
                let owner = state.owner(kind, &item.id);
                let locally_modified = owner.is_some_and(|owner| match kind {
                    ManagedAssetKind::Action => workbench
                        .custom_actions
                        .iter()
                        .find(|action| action.id == item.id)
                        .is_some_and(|action| is_action_locally_modified(owner, action)),
                    ManagedAssetKind::Workflow => workbench
                        .workflows
                        .iter()
                        .find(|flow| flow.id == item.id)
                        .is_some_and(|flow| is_workflow_locally_modified(owner, flow)),
                    ManagedAssetKind::Plugin => false,
                });
                let code_order = if kind == ManagedAssetKind::Plugin {
                    parsed
                        .plugins
                        .iter()
                        .find(|p| p.id == item.id)
                        .zip(catalog.plugins.iter().find(|p| p.id == item.id))
                        .and_then(|(incoming, old)| plugins::lyrico::code_order(incoming, old))
                } else {
                    None
                };
                let version_conflict =
                    code_order.map(|order| !order.is_gt()).unwrap_or_else(|| {
                        item.installed_version.as_deref().is_some_and(|version| {
                            requires_override(&item.incoming_version, version, true)
                        })
                    });
                if (locally_modified || version_conflict)
                    && cross_package_differs(
                        &item,
                        &parsed.plugins,
                        &parsed.actions,
                        &parsed.workflows,
                        catalog,
                        workbench,
                    )
                {
                    ensure!(
                        options.allow_override,
                        "「{}」接管时需要确认版本覆盖",
                        item.name
                    );
                }
            }
            _ => {}
        }
        if unchanged {
            outcome.skipped_unchanged += 1;
        }
        state.claim(if independent { "" } else { &package.id }, kind, &item.id);
        match kind {
            ManagedAssetKind::Plugin => {
                let mut incoming = parsed
                    .plugins
                    .iter()
                    .find(|plugin| plugin.id == item.id)
                    .context("插件条目不存在")?
                    .clone();
                incoming.package_id.clone_from(&package.id);
                incoming.package_name = package.display_name().to_owned();
                let subscription = if legacy_plugin_package(package.source_kind) {
                    package.subscription_url.clone()
                } else {
                    None
                };
                incoming.subscription.clone_from(&subscription);
                incoming.auto_update = package.auto_update;
                incoming.interval_hours = package.interval_hours;
                if !unchanged {
                    install::merge_imported_plugins_pub(catalog, vec![incoming]);
                    outcome.installed_plugins += 1;
                }
                let plugin = catalog
                    .plugins
                    .iter_mut()
                    .find(|plugin| plugin.id == item.id)
                    .context("安装后的插件不存在")?;
                plugin.package_id.clone_from(&package.id);
                plugin.package_name = package.display_name().to_owned();
                plugin.subscription = subscription;
                if !package.plugin_ids.contains(&item.id) {
                    package.plugin_ids.push(item.id.clone());
                }
                package.removed_upstream_plugins.retain(|id| id != &item.id);
            }
            ManagedAssetKind::Action => {
                if !unchanged {
                    let mut incoming: Vec<_> = parsed
                        .actions
                        .iter()
                        .filter(|action| action.id == item.id)
                        .cloned()
                        .collect();
                    for action in &mut incoming {
                        if !options.preserve_action_groups {
                            action.group.clear();
                        }
                    }
                    let head = incoming
                        .iter()
                        .position(|action| action.version == item.incoming_version)
                        .context("动作主修订不存在")?;
                    let head = incoming.remove(head);
                    workbench.install_imported_action(head, true)?;
                    for action in incoming {
                        if let Some(old) = workbench
                            .action_history
                            .iter_mut()
                            .find(|old| old.id == action.id && old.version == action.version)
                        {
                            if action_content_hash(old) != action_content_hash(&action) {
                                *old = action;
                            }
                        } else {
                            workbench.install_revision(action, false)?;
                        }
                    }
                    outcome.installed_actions += 1;
                }
                let action = workbench
                    .custom_actions
                    .iter()
                    .find(|action| action.id == item.id)
                    .context("安装后的动作不存在")?;
                upsert_record(
                    &mut package.actions,
                    record(&action.id, &action.version, action_content_hash(action)),
                );
            }
            ManagedAssetKind::Workflow => {
                if !unchanged {
                    let mut flow = parsed
                        .workflows
                        .iter()
                        .find(|flow| flow.id == item.id)
                        .context("流程条目不存在")?
                        .clone();
                    let revisions = workbench.revisions();
                    let action_ids = revisions.iter().map(|action| action.id.as_str()).collect();
                    workbench::validate_workflow(&flow, &action_ids)?;
                    let builtin = workbench::builtin_action_ids();
                    for step in &flow.steps {
                        ensure!(
                            step.action_version.is_empty()
                                || builtin.contains(&step.action_id.as_str())
                                || revisions.iter().any(|action| action.id == step.action_id
                                    && action.version == step.action_version),
                            "步骤 {} 缺少动作修订 {} {}",
                            step.id,
                            step.action_id,
                            step.action_version
                        );
                    }
                    if backup.is_none() {
                        pin_flow(&mut flow, &revisions);
                    }
                    if let Some(old) = workbench.workflows.iter_mut().find(|old| old.id == flow.id)
                    {
                        flow.enabled = old.enabled;
                        *old = flow;
                    } else {
                        workbench.workflows.push(flow);
                    }
                    outcome.installed_workflows += 1;
                }
                let flow = workbench
                    .workflows
                    .iter()
                    .find(|flow| flow.id == item.id)
                    .context("安装后的流程不存在")?;
                upsert_record(
                    &mut package.workflows,
                    record(&flow.id, &flow.version, workflow_content_hash(flow)),
                );
            }
        }
        package
            .pending_local_conflicts
            .retain(|conflict| conflict.asset_kind != kind || conflict.asset_id != item.id);
    }
    if outcome.installed_plugins + outcome.installed_actions + outcome.installed_workflows > 0 {
        package.updated_at = now;
    }
    outcome.package_name = package.display_name().to_owned();
    if !independent {
        state.packages.insert(package.id.clone(), package);
    }
    state.prune();
    Ok(outcome)
}

fn cross_package_differs(
    item: &ImportItemPreview,
    plugins: &[Plugin],
    actions: &[CustomAction],
    flows: &[Workflow],
    catalog: &Catalog,
    workbench: &WorkbenchState,
) -> bool {
    match item.kind.asset() {
        ManagedAssetKind::Plugin => plugins
            .iter()
            .find(|plugin| plugin.id == item.id)
            .zip(catalog.plugins.iter().find(|plugin| plugin.id == item.id))
            .is_some_and(|(incoming, old)| !install::same_plugin_content_pub(incoming, old)),
        ManagedAssetKind::Action => {
            actions
                .iter()
                .filter(|action| action.id == item.id)
                .any(|incoming| {
                    workbench
                        .custom_actions
                        .iter()
                        .chain(&workbench.action_history)
                        .any(|old| {
                            old.id == item.id
                                && (old.version == incoming.version
                                    || incoming.version == item.incoming_version)
                                && action_content_hash(incoming) != action_content_hash(old)
                        })
                })
        }
        ManagedAssetKind::Workflow => flows
            .iter()
            .find(|flow| flow.id == item.id)
            .zip(workbench.workflows.iter().find(|flow| flow.id == item.id))
            .is_some_and(|(incoming, old)| {
                comparable_flow_hash(incoming, workbench) != comparable_flow_hash(old, workbench)
            }),
    }
}

fn commit(
    stores: &Stores<'_>,
    preview: ImportPreview,
    options: &ImportOptions,
    workbench: &mut WorkbenchState,
) -> Result<ImportOutcome> {
    let mut state = lock(stores.registry());
    publish(
        stores,
        &mut state,
        workbench,
        |state, catalog, workbench| {
            let mut parsed = preview.parsed;
            legacy_identity(&mut parsed, state);
            let fresh = preview_for(parsed, catalog, workbench, state);
            install_assets(state, catalog, workbench, fresh, options, false)
        },
    )
}

pub fn commit_import(
    preview: ImportPreview,
    options: &ImportOptions,
    workbench: &mut WorkbenchState,
) -> Result<ImportOutcome> {
    commit(&Stores::Live, preview, options, workbench)
}

fn commit_groups(
    stores: &Stores<'_>,
    groups: Vec<(ImportPreview, ImportOptions)>,
    workbench: &mut WorkbenchState,
) -> Result<ImportOutcome> {
    let mut state = lock(stores.registry());
    publish(
        stores,
        &mut state,
        workbench,
        |state, catalog, workbench| {
            let mut total = ImportOutcome::default();
            for workflows in [false, true] {
                for (preview, options) in &groups {
                    let mut options = options.clone();
                    if workflows {
                        options.selected_plugins.clear();
                        options.selected_actions.clear();
                    } else {
                        options.selected_workflows.clear();
                    }
                    if options.selected_plugins.is_empty()
                        && options.selected_actions.is_empty()
                        && options.selected_workflows.is_empty()
                    {
                        continue;
                    }
                    let mut parsed = preview.parsed.clone();
                    legacy_identity(&mut parsed, state);
                    let fresh = preview_for(parsed, catalog, workbench, state);
                    let outcome =
                        install_assets(state, catalog, workbench, fresh, &options, false)?;
                    total.installed_plugins += outcome.installed_plugins;
                    total.installed_actions += outcome.installed_actions;
                    total.installed_workflows += outcome.installed_workflows;
                    total.skipped_unchanged += outcome.skipped_unchanged;
                }
            }
            Ok(total)
        },
    )
}

pub fn commit_import_groups(
    groups: Vec<(ImportPreview, ImportOptions)>,
    workbench: &mut WorkbenchState,
) -> Result<ImportOutcome> {
    commit_groups(&Stores::Live, groups, workbench)
}

#[derive(Clone, Debug, Default)]
pub struct PackageSyncResult {
    pub package_id: String,
    pub package_name: String,
    pub updated_plugins: usize,
    pub updated_actions: usize,
    pub updated_workflows: usize,
    pub skipped_local_modifications: usize,
    pub upstream_removed: usize,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SyncSummary {
    pub checked: usize,
    pub updated_packages: usize,
    pub updated_items: usize,
    pub skipped_local_modifications: usize,
    pub failed: usize,
    pub results: Vec<PackageSyncResult>,
}

pub async fn update_due_packages(force: bool) -> Result<SyncSummary> {
    let stores = Stores::Live;
    let catalog = plugins::summaries();
    let ids: Vec<_> = {
        let mut registry = lock(stores.registry());
        migrate(&mut registry, &stores.path(), &catalog)?;
        let now = plugins::now();
        registry
            .packages
            .values()
            .filter(|package| {
                package.subscription_url.is_some()
                    && (force
                        || (package.auto_update
                            && now.saturating_sub(package.checked_at)
                                >= package.interval_hours.clamp(1, 8760) * 3600))
            })
            .map(|package| package.id.clone())
            .collect()
    };
    let mut summary = SyncSummary::default();
    for id in ids {
        let result = match update_with(&stores, &id, false, true).await {
            Ok(result) => result,
            Err(error) => PackageSyncResult {
                package_id: id,
                error: Some(plugins::diagnostic(&error)),
                ..Default::default()
            },
        };
        let updated = result.updated_plugins + result.updated_actions + result.updated_workflows;
        summary.checked += 1;
        summary.updated_packages += usize::from(updated > 0);
        summary.updated_items += updated;
        summary.skipped_local_modifications += result.skipped_local_modifications;
        summary.failed += usize::from(result.error.is_some());
        summary.results.push(result);
    }
    Ok(summary)
}

pub async fn update_package(
    package_id: &str,
    force_overwrite_local: bool,
) -> Result<PackageSyncResult> {
    {
        let mut state = lock(registry());
        migrate(&mut state, &registry_path(), &plugins::summaries())?;
    }
    update_with(&Stores::Live, package_id, force_overwrite_local, true).await
}

async fn update_with(
    stores: &Stores<'_>,
    package_id: &str,
    force: bool,
    validate_plugins: bool,
) -> Result<PackageSyncResult> {
    let (package, url, token) = {
        let mut state = lock(stores.registry());
        let package = state
            .packages
            .get(package_id)
            .with_context(|| format!("扩展包不存在：{package_id}"))?
            .clone();
        let url = package
            .subscription_url
            .clone()
            .context("扩展包没有订阅地址")?;
        let token = NEXT_SYNC.fetch_add(1, Ordering::Relaxed);
        state.sync_tokens.insert(package_id.to_owned(), token);
        (package, url, token)
    };
    let result = async {
        let workbench = stores.load_workbench()?;
        let installed = workbench.revisions();
        let target = (package.source_kind == PackageSourceKind::LyricoBundle
            && package.is_single_plugin())
        .then(|| package.plugin_ids[0].as_str());
        let mut parsed = parse_scoped_input(url, &installed, validate_plugins, target).await?;
        for plugin in &parsed.plugins {
            if let Some(error) = &plugin.last_error {
                bail!("插件「{}」校验失败：{error}", plugin.name);
            }
        }
        parsed.package_id = package_id.to_owned();
        Ok::<_, anyhow::Error>(parsed)
    }
    .await;

    let mut registry = lock(stores.registry());
    let mut sync = PackageSyncResult {
        package_id: package_id.to_owned(),
        package_name: package.display_name().to_owned(),
        ..Default::default()
    };
    if registry.sync_tokens.get(package_id) != Some(&token)
        || !registry.packages.contains_key(package_id)
    {
        return Ok(sync);
    }
    registry.sync_tokens.remove(package_id);
    let result = result.and_then(|parsed| {
        let mut workbench = stores.load_workbench()?;
        publish(
            stores,
            &mut registry,
            &mut workbench,
            |state, catalog, workbench| {
                apply_update(state, catalog, workbench, parsed, force, &mut sync)
            },
        )
    });
    if let Err(error) = result {
        let message = plugins::diagnostic(&error);
        let mut next = registry.clone();
        if let Some(package) = next.packages.get_mut(package_id) {
            package.last_error = Some(message.clone());
            package.checked_at = plugins::now();
            save_registry_at(&stores.path(), &next)?;
            *registry = next;
        }
        sync = PackageSyncResult {
            error: Some(message),
            package_id: sync.package_id,
            package_name: sync.package_name,
            ..Default::default()
        };
    }
    Ok(sync)
}

fn apply_update(
    state: &mut PackageRegistry,
    catalog: &mut Catalog,
    workbench: &mut WorkbenchState,
    parsed: ParsedPackage,
    force: bool,
    sync: &mut PackageSyncResult,
) -> Result<()> {
    let id = parsed.package_id.clone();
    let preview = preview_for(parsed, catalog, workbench, state);
    let mut options = ImportOptions {
        allow_override: force,
        preserve_action_groups: true,
        ..Default::default()
    };
    let mut pending = Vec::new();
    let legacy_plugin_update = state
        .packages
        .get(&id)
        .is_some_and(|package| legacy_plugin_package(package.source_kind));
    for item in &preview.items {
        let kind = item.kind.asset();
        let owned = state
            .owner(kind, &item.id)
            .is_some_and(|package| package.id == id);
        if matches!(item.status, ImportItemStatus::CrossPackageOwner { .. })
            || !owned && item.installed_version.is_some()
            || !force
                && !(kind == ManagedAssetKind::Plugin
                    && legacy_plugin_update
                    && unversioned_subscription(&preview.parsed.plugins, catalog, &item.id))
                && matches!(
                    item.status,
                    ImportItemStatus::LocallyModified | ImportItemStatus::VersionConflict
                )
        {
            sync.skipped_local_modifications +=
                usize::from(item.status == ImportItemStatus::LocallyModified);
            pending.push(PendingUpdateConflict {
                asset_kind: kind,
                asset_id: item.id.clone(),
                asset_name: item.name.clone(),
                installed_version: item.installed_version.clone().unwrap_or_default(),
                incoming_version: item.incoming_version.clone(),
            });
            continue;
        }
        match kind {
            ManagedAssetKind::Plugin => &mut options.selected_plugins,
            ManagedAssetKind::Action => &mut options.selected_actions,
            ManagedAssetKind::Workflow => &mut options.selected_workflows,
        }
        .insert(item.id.clone());
    }
    let available = workbench.revisions();
    let builtin = workbench::builtin_action_ids();
    for flow in &preview.parsed.workflows {
        if !options.selected_workflows.contains(&flow.id) {
            continue;
        }
        let missing = flow.steps.iter().any(|step| {
            !builtin.contains(&step.action_id.as_str())
                && !available
                    .iter()
                    .any(|action| action_matches_step(action, step))
                && !preview.parsed.actions.iter().any(|action| {
                    options.selected_actions.contains(&action.id)
                        && action_matches_step(action, step)
                })
        });
        if missing {
            options.selected_workflows.remove(&flow.id);
            pending.push(PendingUpdateConflict {
                asset_kind: ManagedAssetKind::Workflow,
                asset_id: flow.id.clone(),
                asset_name: flow.name.clone(),
                installed_version: workbench
                    .workflows
                    .iter()
                    .find(|old| old.id == flow.id)
                    .map(|old| old.version.clone())
                    .unwrap_or_default(),
                incoming_version: flow.version.clone(),
            });
        }
    }
    let upstream: HashSet<_> = preview
        .items
        .iter()
        .map(|item| (item.kind.asset(), item.id.clone()))
        .collect();
    let outcome = install_assets(state, catalog, workbench, preview, &options, true)?;
    let package = state
        .packages
        .get_mut(&id)
        .context("扩展包在更新期间被移除")?;
    package.removed_upstream_plugins = package
        .plugin_ids
        .iter()
        .filter(|id| !upstream.contains(&(ManagedAssetKind::Plugin, (*id).clone())))
        .cloned()
        .collect();
    for (kind, records) in [
        (ManagedAssetKind::Action, &mut package.actions),
        (ManagedAssetKind::Workflow, &mut package.workflows),
    ] {
        for record in records {
            record.upstream_removed = !upstream.contains(&(kind, record.id.clone()));
            sync.upstream_removed += usize::from(record.upstream_removed);
        }
    }
    package.pending_local_conflicts = pending;
    package.last_error = None;
    package.checked_at = plugins::now();
    sync.package_name = package.display_name().to_owned();
    sync.updated_plugins = outcome.installed_plugins;
    sync.updated_actions = outcome.installed_actions;
    sync.updated_workflows = outcome.installed_workflows;
    sync.upstream_removed += package.removed_upstream_plugins.len();
    Ok(())
}

fn action_matches_step(action: &CustomAction, step: &workbench::WorkflowStep) -> bool {
    action.id == step.action_id
        && (step.action_version.is_empty() || action.version == step.action_version)
}

#[derive(Clone, Debug)]
pub struct AssetRef {
    pub id: String,
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug)]
pub struct ExternalActionUsage {
    pub action_id: String,
    pub action_name: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub step_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ExternalPluginUsage {
    pub plugin_id: String,
    pub plugin_name: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub step_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct UninstallPlan {
    pub package_id: String,
    pub package_name: String,
    pub plugins: Vec<AssetRef>,
    pub actions: Vec<AssetRef>,
    pub workflows: Vec<AssetRef>,
    pub external_action_usages: Vec<ExternalActionUsage>,
    pub external_plugin_usages: Vec<ExternalPluginUsage>,
}

impl UninstallPlan {
    pub fn has_external_dependencies(&self) -> bool {
        !self.external_action_usages.is_empty() || !self.external_plugin_usages.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UninstallMode {
    KeepReferencedAssets,
    ForceDeleteAll,
}

#[derive(Clone, Debug, Default)]
pub struct UninstallOutcome {
    pub removed_plugins: usize,
    pub removed_actions: usize,
    pub removed_workflows: usize,
    pub detached_actions: usize,
    pub kept_plugins: usize,
}

fn action_usages<'a>(
    action_ids: &[String],
    workflows: impl Iterator<Item = &'a Workflow>,
    workbench: &WorkbenchState,
) -> Vec<ExternalActionUsage> {
    let ids: HashSet<_> = action_ids.iter().map(String::as_str).collect();
    let mut usages = Vec::new();
    for flow in workflows {
        let mut steps = BTreeMap::<&str, Vec<String>>::new();
        for step in &flow.steps {
            if ids.contains(step.action_id.as_str()) {
                steps
                    .entry(&step.action_id)
                    .or_default()
                    .push(step.id.clone());
            }
        }
        for (id, step_ids) in steps {
            let action = workbench
                .custom_actions
                .iter()
                .chain(&workbench.action_history)
                .find(|action| action.id == id);
            usages.push(ExternalActionUsage {
                action_id: id.to_owned(),
                action_name: action.map_or(id, |action| &action.name).to_owned(),
                workflow_id: flow.id.clone(),
                workflow_name: flow.name.clone(),
                step_ids,
            });
        }
    }
    usages
}

pub fn analyze_action_delete_usages(
    action_ids: &[String],
    workbench: &WorkbenchState,
) -> Vec<ExternalActionUsage> {
    action_usages(action_ids, workbench.workflows.iter(), workbench)
}

fn contains_plugin(value: &Value, id: &str, inspect: bool) -> bool {
    fn matches_id(value: &str, id: &str) -> bool {
        value == id
            || value
                .strip_prefix(id)
                .is_some_and(|suffix| suffix.starts_with(':'))
    }
    match value {
        Value::String(value) => inspect && matches_id(value, id),
        Value::Array(values) => values
            .iter()
            .any(|value| contains_plugin(value, id, inspect)),
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            (inspect && matches_id(key, id))
                || contains_plugin(
                    value,
                    id,
                    inspect
                        || matches!(
                            key.as_str(),
                            "plugin_id"
                                | "plugin_ids"
                                | "source_id"
                                | "source_ids"
                                | "plugins"
                                | "sources"
                        ),
                )
        }),
        _ => false,
    }
}

fn plugin_usages<'a>(
    plugins: &[AssetRef],
    workflows: impl Iterator<Item = &'a Workflow>,
) -> Vec<ExternalPluginUsage> {
    let mut usages = Vec::new();
    for flow in workflows {
        for plugin in plugins {
            let step_ids: Vec<_> = flow
                .steps
                .iter()
                .filter(|step| {
                    contains_plugin(&Value::Object(step.parameters.clone()), &plugin.id, false)
                })
                .map(|step| step.id.clone())
                .collect();
            if !step_ids.is_empty() {
                usages.push(ExternalPluginUsage {
                    plugin_id: plugin.id.clone(),
                    plugin_name: plugin.name.clone(),
                    workflow_id: flow.id.clone(),
                    workflow_name: flow.name.clone(),
                    step_ids,
                });
            }
        }
    }
    usages
}

pub fn analyze_plugin_delete_usages(
    plugin: &Plugin,
    workbench: &WorkbenchState,
) -> Vec<ExternalPluginUsage> {
    let asset = AssetRef {
        id: plugin.id.clone(),
        name: plugin.display_name().to_owned(),
        version: plugin.version.clone(),
    };
    plugin_usages(&[asset], workbench.workflows.iter())
}

fn uninstall_plan(
    package: &InstalledPackage,
    catalog: &Catalog,
    workbench: &WorkbenchState,
) -> UninstallPlan {
    let external = || {
        workbench
            .workflows
            .iter()
            .filter(|flow| !package.contains(ManagedAssetKind::Workflow, &flow.id))
    };
    let plugins: Vec<_> = catalog
        .plugins
        .iter()
        .filter(|plugin| package.contains(ManagedAssetKind::Plugin, &plugin.id))
        .map(|plugin| AssetRef {
            id: plugin.id.clone(),
            name: plugin.display_name().to_owned(),
            version: plugin.version.clone(),
        })
        .collect();
    let actions = package
        .actions
        .iter()
        .filter_map(|record| {
            workbench
                .custom_actions
                .iter()
                .chain(&workbench.action_history)
                .find(|action| action.id == record.id)
        })
        .map(|action| AssetRef {
            id: action.id.clone(),
            name: action.name.clone(),
            version: action.version.clone(),
        })
        .collect();
    let workflows = workbench
        .workflows
        .iter()
        .filter(|flow| package.contains(ManagedAssetKind::Workflow, &flow.id))
        .map(|flow| AssetRef {
            id: flow.id.clone(),
            name: flow.name.clone(),
            version: flow.version.clone(),
        })
        .collect();
    let external_action_usages = action_usages(
        &package
            .actions
            .iter()
            .map(|action| action.id.clone())
            .collect::<Vec<_>>(),
        external(),
        workbench,
    );
    let external_plugin_usages = plugin_usages(&plugins, external());
    UninstallPlan {
        package_id: package.id.clone(),
        package_name: package.display_name().to_owned(),
        plugins,
        actions,
        workflows,
        external_action_usages,
        external_plugin_usages,
    }
}

pub fn analyze_uninstall(
    package_id: &str,
    catalog: &Catalog,
    workbench: &WorkbenchState,
) -> Result<UninstallPlan> {
    let mut state = lock(registry()).clone();
    state.migrate_catalog(catalog);
    let package = state.packages.get(package_id).context("扩展包不存在")?;
    Ok(uninstall_plan(package, catalog, workbench))
}

fn remove_plugins(catalog: &mut Catalog, ids: &[String]) {
    let removed = |value: &str| {
        ids.iter().any(|id| {
            value == id
                || value
                    .strip_prefix(id)
                    .is_some_and(|suffix| suffix.starts_with(':'))
        })
    };
    catalog.plugins.retain(|plugin| !ids.contains(&plugin.id));
    catalog.disabled_sources.retain(|key| !removed(key));
    for order in catalog.source_orders.values_mut() {
        order.retain(|key| !removed(key));
    }
}

fn keep_plugin_independently(state: &mut PackageRegistry, plugin: &mut Plugin, now: u64) {
    let name = plugin.display_name().to_owned();
    let base = format!(
        "standalone.{}",
        hex::encode(Sha256::digest(plugin.id.as_bytes()))
    );
    let mut id = base.clone();
    let mut suffix = 0;
    while state.packages.contains_key(&id) {
        suffix += 1;
        id = format!("{base}.{suffix}");
    }
    plugin.package_id.clone_from(&id);
    plugin.package_name.clone_from(&name);
    plugin.subscription = None;
    plugin.auto_update = false;
    plugin.last_error = None;
    state.packages.insert(
        id.clone(),
        InstalledPackage {
            id,
            name,
            version: plugin.version.clone(),
            plugin_ids: vec![plugin.id.clone()],
            source_kind: if plugin.kind == Kind::Lx {
                PackageSourceKind::LxScript
            } else if plugin.kind == Kind::FoliumSource {
                PackageSourceKind::FoliumSource
            } else {
                PackageSourceKind::LyricoBundle
            },
            author: manifest_string(plugin, "author"),
            description: manifest_string(plugin, "description"),
            homepage: manifest_string(plugin, "homepage"),
            updated_at: now,
            ..Default::default()
        },
    );
}

fn uninstall(
    stores: &Stores<'_>,
    package_id: &str,
    mode: UninstallMode,
    workbench: &mut WorkbenchState,
) -> Result<UninstallOutcome> {
    let mut state = lock(stores.registry());
    let (outcome, removed_plugins) = publish(
        stores,
        &mut state,
        workbench,
        |state, catalog, workbench| {
            let package = state
                .packages
                .get(package_id)
                .context("扩展包不存在")?
                .clone();
            let plan = uninstall_plan(&package, catalog, workbench);
            let keep = mode == UninstallMode::KeepReferencedAssets;
            let kept_actions: HashSet<_> = plan
                .external_action_usages
                .iter()
                .filter(|_| keep)
                .map(|usage| usage.action_id.as_str())
                .collect();
            let kept_plugins: HashSet<_> = plan
                .external_plugin_usages
                .iter()
                .filter(|_| keep)
                .map(|usage| usage.plugin_id.as_str())
                .collect();
            let remove_actions = |action: &CustomAction| {
                !package.contains(ManagedAssetKind::Action, &action.id)
                    || kept_actions.contains(action.id.as_str())
            };
            workbench.custom_actions.retain(remove_actions);
            workbench.action_history.retain(remove_actions);
            workbench
                .workflows
                .retain(|flow| !package.contains(ManagedAssetKind::Workflow, &flow.id));
            let removed_plugins: Vec<_> = package
                .plugin_ids
                .iter()
                .filter(|id| !kept_plugins.contains(id.as_str()))
                .cloned()
                .collect();
            let now = plugins::now();
            for plugin in &mut catalog.plugins {
                if kept_plugins.contains(plugin.id.as_str()) {
                    keep_plugin_independently(state, plugin, now);
                }
            }
            remove_plugins(catalog, &removed_plugins);
            state.packages.remove(package_id);
            state.sync_tokens.remove(package_id);
            let outcome = UninstallOutcome {
                removed_plugins: plan.plugins.len() - kept_plugins.len(),
                removed_actions: plan
                    .actions
                    .iter()
                    .filter(|action| !kept_actions.contains(action.id.as_str()))
                    .count(),
                removed_workflows: plan.workflows.len(),
                detached_actions: plan
                    .actions
                    .iter()
                    .filter(|action| kept_actions.contains(action.id.as_str()))
                    .count(),
                kept_plugins: kept_plugins.len(),
            };
            Ok((outcome, removed_plugins))
        },
    )?;
    stores.delete_credentials(&removed_plugins)?;
    Ok(outcome)
}

pub fn execute_uninstall(
    package_id: &str,
    mode: UninstallMode,
    workbench: &mut WorkbenchState,
) -> Result<UninstallOutcome> {
    uninstall(&Stores::Live, package_id, mode, workbench)
}

fn remove_orphan(
    stores: &Stores<'_>,
    package_id: &str,
    kind: ManagedAssetKind,
    asset_id: &str,
    workbench: &mut WorkbenchState,
) -> Result<()> {
    let mut state = lock(stores.registry());
    publish(
        stores,
        &mut state,
        workbench,
        |state, catalog, workbench| {
            let package = state.packages.get_mut(package_id).context("扩展包不存在")?;
            let flagged = match kind {
                ManagedAssetKind::Plugin => package
                    .removed_upstream_plugins
                    .iter()
                    .any(|id| id == asset_id),
                ManagedAssetKind::Action => package
                    .actions
                    .iter()
                    .any(|action| action.id == asset_id && action.upstream_removed),
                ManagedAssetKind::Workflow => package
                    .workflows
                    .iter()
                    .any(|flow| flow.id == asset_id && flow.upstream_removed),
            };
            ensure!(flagged, "仅可移除已从上游删除的资产");
            match kind {
                ManagedAssetKind::Plugin => {
                    let assets = [AssetRef {
                        id: asset_id.into(),
                        name: asset_id.into(),
                        version: String::new(),
                    }];
                    ensure!(
                        plugin_usages(&assets, workbench.workflows.iter()).is_empty(),
                        "仍有流程引用此插件"
                    );
                    remove_plugins(catalog, &[asset_id.into()]);
                }
                ManagedAssetKind::Action => {
                    ensure!(
                        analyze_action_delete_usages(&[asset_id.into()], workbench).is_empty(),
                        "仍有流程引用此动作"
                    );
                    workbench
                        .custom_actions
                        .retain(|action| action.id != asset_id);
                    workbench
                        .action_history
                        .retain(|action| action.id != asset_id);
                }
                ManagedAssetKind::Workflow => {
                    workbench.workflows.retain(|flow| flow.id != asset_id)
                }
            }
            package.forget(kind, asset_id);
            state.prune();
            Ok(())
        },
    )?;
    if kind == ManagedAssetKind::Plugin {
        stores.delete_credentials(&[asset_id.into()])?;
    }
    Ok(())
}

pub fn remove_upstream_orphan_asset(
    package_id: &str,
    kind: ManagedAssetKind,
    asset_id: &str,
    workbench: &mut WorkbenchState,
) -> Result<()> {
    remove_orphan(&Stores::Live, package_id, kind, asset_id, workbench)
}

fn forget_asset(stores: &Stores<'_>, kind: ManagedAssetKind, id: &str) -> Result<()> {
    let mut state = lock(stores.registry());
    let mut next = state.clone();
    for package in next
        .packages
        .values_mut()
        .filter(|package| package.contains(kind, id))
    {
        package.forget(kind, id);
        next.sync_tokens.remove(&package.id);
    }
    next.prune();
    if next.packages != state.packages {
        save_registry_at(&stores.path(), &next)?;
        *state = next;
    }
    Ok(())
}

pub fn detach_action_from_package(action_id: &str) -> Result<()> {
    forget_asset(&Stores::Live, ManagedAssetKind::Action, action_id)
}

pub fn detach_workflow_from_package(workflow_id: &str) -> Result<()> {
    forget_asset(&Stores::Live, ManagedAssetKind::Workflow, workflow_id)
}

pub fn on_action_deleted(action_id: &str) {
    let _ = detach_action_from_package(action_id);
}
pub fn on_workflow_deleted(workflow_id: &str) {
    let _ = detach_workflow_from_package(workflow_id);
}
pub fn on_plugin_deleted(plugin_id: &str) -> Result<()> {
    delete_plugin(&Stores::Live, plugin_id)
}

fn delete_plugin(stores: &Stores<'_>, plugin_id: &str) -> Result<()> {
    let ids = [plugin_id.to_owned()];
    {
        let mut state = lock(stores.registry());
        publish(
            stores,
            &mut state,
            &mut WorkbenchState::default(),
            |state, catalog, _| {
                remove_plugins(catalog, &ids);
                for package in state
                    .packages
                    .values_mut()
                    .filter(|package| package.contains(ManagedAssetKind::Plugin, plugin_id))
                {
                    package.forget(ManagedAssetKind::Plugin, plugin_id);
                    state.sync_tokens.remove(&package.id);
                }
                state.prune();
                Ok(())
            },
        )?;
    }
    stores.delete_credentials(&ids)
}

pub enum PluginSubscriptionChange {
    Address(String),
    AutoUpdate(bool),
    IntervalHours(u64),
}

pub fn shared_plugin_subscription_owner(plugin_id: &str) -> Option<String> {
    lock(registry())
        .owner(ManagedAssetKind::Plugin, plugin_id)
        .filter(|package| !package.is_single_plugin())
        .map(|package| package.id.clone())
}

pub fn set_plugin_subscription(plugin_id: &str, change: PluginSubscriptionChange) -> Result<()> {
    update_plugin_subscription(&Stores::Live, plugin_id, change)
}

fn update_plugin_subscription(
    stores: &Stores<'_>,
    plugin_id: &str,
    change: PluginSubscriptionChange,
) -> Result<()> {
    let mut state = lock(stores.registry());
    publish(
        stores,
        &mut state,
        &mut WorkbenchState::default(),
        |state, catalog, _| {
            let package_id = state
                .owner(ManagedAssetKind::Plugin, plugin_id)
                .filter(|package| package.is_single_plugin())
                .context("请在扩展包详情管理共享订阅")?
                .id
                .clone();
            let package = state
                .packages
                .get_mut(&package_id)
                .context("扩展包不存在")?;
            let plugin = catalog
                .plugins
                .iter_mut()
                .find(|plugin| plugin.id == plugin_id)
                .context("来源已移除")?;
            let previous_address = plugin.subscription.clone();
            ensure!(
                previous_address.is_some()
                    || (plugin.kind == Kind::Lyrico
                        && plugin.manifest["updateUrl"].is_string()
                        && matches!(change, PluginSubscriptionChange::Address(_))),
                "来源没有订阅地址"
            );
            match change {
                PluginSubscriptionChange::Address(address) => {
                    ensure!(
                        reqwest::Url::parse(address.trim())
                            .is_ok_and(|url| install::validate_download_url(&url).is_ok()
                                && url.fragment().is_none()),
                        "请输入有效的 HTTP(S) 订阅地址"
                    );
                    plugin.subscription = Some(install::normalize_url(address.trim()));
                }
                PluginSubscriptionChange::AutoUpdate(enabled) => {
                    plugin.auto_update = enabled;
                }
                PluginSubscriptionChange::IntervalHours(hours) => {
                    ensure!((1..=8760).contains(&hours), "间隔应为 1–8760 小时");
                    plugin.interval_hours = hours;
                }
            }
            if package.subscription_url != plugin.subscription
                || plugin.subscription != previous_address
            {
                package.subscription_url.clone_from(&plugin.subscription);
                package.checked_at = 0;
                plugin.checked_at = 0;
                package.last_error = None;
                plugin.last_error = None;
                state.sync_tokens.remove(&package_id);
            }
            package.auto_update = plugin.auto_update;
            package.interval_hours = plugin.interval_hours.clamp(1, 8760);
            plugin.interval_hours = package.interval_hours;
            Ok(())
        },
    )
}

fn mutate_package(
    package_id: &str,
    change: impl FnOnce(&mut InstalledPackage, &mut Catalog),
) -> Result<()> {
    let stores = Stores::Live;
    let mut state = lock(stores.registry());
    publish(
        &stores,
        &mut state,
        &mut WorkbenchState::default(),
        |state, catalog, _| {
            let package = state.packages.get_mut(package_id).context("扩展包不存在")?;
            change(package, catalog);
            Ok(())
        },
    )
}

pub fn rename_package_unified(package_id: &str, new_name: &str) -> Result<()> {
    let new_name = new_name.trim();
    ensure!(
        !new_name.is_empty() && new_name.chars().count() <= 120,
        "扩展包名称需要 1 到 120 个字符"
    );
    mutate_package(package_id, |package, catalog| {
        package.custom_name = Some(new_name.to_owned());
        for plugin in catalog
            .plugins
            .iter_mut()
            .filter(|plugin| package.contains(ManagedAssetKind::Plugin, &plugin.id))
        {
            plugin.package_name = new_name.to_owned();
        }
    })
}

pub fn set_package_policy(package_id: &str, auto_update: bool, interval_hours: u64) -> Result<()> {
    mutate_package(package_id, |package, catalog| {
        package.auto_update = auto_update;
        package.interval_hours = interval_hours.clamp(1, 8760);
        for plugin in catalog
            .plugins
            .iter_mut()
            .filter(|plugin| package.contains(ManagedAssetKind::Plugin, &plugin.id))
        {
            plugin.auto_update = auto_update;
            plugin.interval_hours = package.interval_hours;
        }
    })
}

pub fn set_package_plugins_enabled(package_id: &str, enabled: bool) -> Result<()> {
    mutate_package(package_id, |package, catalog| {
        for plugin in catalog
            .plugins
            .iter_mut()
            .filter(|plugin| package.contains(ManagedAssetKind::Plugin, &plugin.id))
        {
            plugin.enabled = enabled;
        }
    })
}

pub fn count_pending_attention() -> usize {
    lock(registry())
        .packages
        .values()
        .map(InstalledPackage::attention_count)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::{
        MDPKG_FORMAT,
        format::tests::{LX_SCRIPT, action, flow},
    };
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        thread,
        time::{Duration, SystemTime},
    };

    struct Fixture {
        root: PathBuf,
        stores: TestStores,
    }

    impl Fixture {
        fn new() -> Self {
            let parent = std::env::temp_dir().canonicalize().unwrap();
            let epoch = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let suffix = NEXT_SYNC.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!(
                "musicdesk-package-test-{}-{epoch}-{suffix}",
                std::process::id()
            ));
            fs::create_dir(&root).unwrap();
            let stores = TestStores {
                registry_path: root.join("packages.json"),
                registry: Mutex::default(),
                catalog: Mutex::default(),
                workbench_path: root.join("workbench.json"),
            };
            Self { root, stores }
        }

        fn backend(&self) -> Stores<'_> {
            Stores::Isolated(&self.stores)
        }

        fn workbench(&self) -> WorkbenchState {
            self.backend().load_workbench().unwrap()
        }

        fn package(&self, id: &str) -> InstalledPackage {
            load_registry_at(&self.stores.registry_path)
                .unwrap()
                .packages[id]
                .clone()
        }

        fn preview(&self, package: ParsedPackage, workbench: &WorkbenchState) -> ImportPreview {
            let backend = self.backend();
            let mut registry = lock(backend.registry()).clone();
            let catalog = backend.catalog();
            registry.migrate_catalog(&catalog);
            preview_for(package, &catalog, workbench, &registry)
        }

        fn install(&self, parsed: ParsedPackage, workbench: &mut WorkbenchState) -> ImportOutcome {
            let preview = self.preview(parsed, workbench);
            let options = ImportOptions::default_from_preview(&preview);
            commit(&self.backend(), preview, &options, workbench).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn package(id: &str, actions: Vec<CustomAction>, workflows: Vec<Workflow>) -> ParsedPackage {
        ParsedPackage {
            package_id: id.into(),
            name: format!("Fixture {id}"),
            version: "1.0.0".into(),
            author: String::new(),
            description: String::new(),
            homepage: String::new(),
            source_kind: PackageSourceKind::MusicDeskPackage,
            subscription_url: None,
            plugins: Vec::new(),
            actions,
            workflows,
            notes: Vec::new(),
            restore: None,
        }
    }

    fn plugin(id: &str) -> Plugin {
        install::make_pub(Kind::Lx, json!({"id":id,"name":"Fixture source","versionName":"1.0.0","capabilities":["musicUrl"]}), LX_SCRIPT.into(), None).unwrap()
    }

    #[tokio::test]
    async fn bulk_backup_restores_original_packages_and_independent_assets() {
        use crate::packages::backup::{self, Group};

        let original = Fixture::new();
        let mut state = original.workbench();
        let mut first = package(
            "backup.first",
            vec![action("user.managed", "1.0.0", 1)],
            vec![],
        );
        first.subscription_url = Some("https://example.com/first.zip".into());
        let managed = first.actions[0].clone();
        original.install(first, &mut state);
        let mut second = package(
            "backup.second",
            vec![],
            vec![flow("managed.flow", "1.0.0", &managed)],
        );
        second.subscription_url = Some("https://example.com/second.zip".into());
        original.install(second, &mut state);
        let standalone = action("user.standalone", "1.0.0", 3);
        let mut changed = workbench::WorkbenchState::default()
            .revisions()
            .into_iter()
            .find(|action| action.id == "musicdesk.copy_file")
            .unwrap();
        changed.version = "90.0.0".into();
        changed.code = "function run() { return 7; }".into();
        changed.implementation = workbench::ActionImplementation::Script {
            source: changed.code.clone(),
        };
        changed.implementation_hash =
            workbench::implementation_digest(&changed.code, &changed.implementation);
        state
            .custom_actions
            .extend([standalone.clone(), changed.clone()]);
        let factory = WorkbenchState::default()
            .revisions()
            .into_iter()
            .find(|action| action.id == "musicdesk.move_file")
            .unwrap();
        state.custom_actions.push(factory.clone());
        let historical = action("user.standalone", "2.0.0", 6);
        state.action_history.push(historical.clone());
        state
            .workflows
            .push(flow("independent.flow", "1.0.0", &historical));
        let catalog = original.backend().catalog();
        let packages = vec![
            original.package("backup.first"),
            original.package("backup.second"),
        ];
        let inventory = backup::inventory(&packages, &state);
        assert!(!inventory.iter().any(|item| item.id == factory.id));
        let selection = inventory.iter().map(backup::Item::key).collect();
        let (bytes, report) = backup::build(&packages, &catalog, &state, &selection).unwrap();
        assert_eq!(
            (report.packages, report.actions, report.workflows),
            (2, 3, 2)
        );
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let names = archive.file_names().collect::<Vec<_>>();
        assert!(names.contains(&"musicdesk-backup.json"));
        assert!(names.contains(&"actions/user.standalone.mdaction.js"));
        assert!(names.contains(&"workflows/independent.flow.mdflow.json"));
        assert_eq!(
            names
                .iter()
                .filter(|name| name.starts_with("packages/"))
                .count(),
            2
        );
        let target = Fixture::new();
        let path = target.root.join("backup.zip");
        backup::save(&path, &bytes).unwrap();
        backup::save(&path, &bytes).unwrap();
        let groups = backup::parse_input(path.to_string_lossy().into_owned(), &[])
            .await
            .unwrap();
        assert_eq!(groups.len(), 4);
        let mut restored = target.workbench();
        let previews = groups
            .iter()
            .cloned()
            .map(|group| {
                let preview = target.preview(group, &restored);
                let options = ImportOptions::default_from_preview(&preview);
                (preview, options)
            })
            .collect();
        let outcome = commit_groups(&target.backend(), previews, &mut restored).unwrap();
        let registry = load_registry_at(&target.stores.registry_path).unwrap();
        assert_eq!(registry.packages.len(), 2);
        for package in &packages {
            let restored_package = &registry.packages[&package.id];
            assert_eq!(restored_package.name, package.name);
            assert_eq!(restored_package.subscription_url, package.subscription_url);
        }
        assert_eq!(outcome.installed_workflows, 2);
        assert_eq!(
            restored
                .custom_actions
                .iter()
                .find(|action| action.id == standalone.id),
            Some(&standalone)
        );
        assert!(restored.custom_actions.contains(&changed));
        assert!(restored.action_history.contains(&historical));
        assert!(
            registry
                .owner(ManagedAssetKind::Action, &standalone.id)
                .is_none()
        );
        assert!(
            registry
                .owner(ManagedAssetKind::Workflow, "independent.flow")
                .is_none()
        );
        assert!(restored.workflows.contains(state.workflows.last().unwrap()));
        let independent = groups
            .iter()
            .find(|group| group.name == "独立动作")
            .unwrap();
        let repeated = target.preview(independent.clone(), &restored);
        assert!(
            repeated
                .items
                .iter()
                .all(|item| item.status == ImportItemStatus::Unchanged)
        );
        restored
            .custom_actions
            .iter_mut()
            .find(|action| action.id == standalone.id)
            .unwrap()
            .description = "本地修改".into();
        let repeated = target.preview(independent.clone(), &restored);
        assert_eq!(
            repeated
                .items
                .iter()
                .find(|item| item.id == standalone.id)
                .unwrap()
                .status,
            ImportItemStatus::VersionConflict
        );
        let selection = [(Group::Actions, standalone.id.clone())]
            .into_iter()
            .collect();
        let (bytes, report) = backup::build(&packages, &catalog, &state, &selection).unwrap();
        assert_eq!((report.packages, report.actions), (0, 1));
        assert_eq!(
            backup::try_parse(bytes, &[], false)
                .await
                .unwrap()
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn bulk_backup_strips_credentials_and_skips_hardcoded_plugin_sources() {
        use crate::packages::{backup, format};
        let mut safe = plugin("fixture.safe");
        safe.kind = Kind::Lyrico;
        safe.manifest = json!({"id":safe.id,"name":safe.name,"version":"1.0.0","entry":"source.js", "capabilities":["getLyrics"],"configFields":[{"key":"private_value","secret":true,"defaultValue":"fixture-secret-default"}],"config":{"private_value":"fixture-secret-manifest","apiKey":"fixture-secret-api-key"}});
        safe.config = json!({"private_value":"fixture-secret-config"});
        let mut unsafe_plugin = plugin("fixture.unsafe");
        unsafe_plugin
            .script
            .push_str("\nconst apiKey = 'fixture-secret-hardcoded';");
        let package = InstalledPackage {
            id: "backup.safe".into(),
            name: "Safe / Example".into(),
            subscription_url: Some("https://example.com/source.zip".into()),
            plugin_ids: vec![safe.id.clone(), unsafe_plugin.id.clone()],
            ..Default::default()
        };
        let catalog = Catalog {
            plugins: vec![safe, unsafe_plugin.clone()],
            ..Default::default()
        };
        let packages = [package];
        let state = WorkbenchState::default();
        let selection = backup::inventory(&packages, &state)
            .iter()
            .map(backup::Item::key)
            .collect();
        let (bytes, report) = backup::build(&packages, &catalog, &state, &selection).unwrap();
        assert_eq!(
            (report.packages, report.plugins, report.skipped.len()),
            (1, 1, 1)
        );
        assert!(report.skipped[0].contains("硬编码凭据"));
        assert!(!report.skipped[0].contains("fixture-secret"));
        let (files, _, _) = format::read_zip(bytes.clone(), 1_000_000, 64).unwrap();
        let inner = files
            .iter()
            .find(|(name, _)| name.starts_with("packages/"))
            .unwrap()
            .1;
        let (package_files, _, _) = format::read_zip(inner.clone(), 1_000_000, 64).unwrap();
        assert!(
            package_files
                .values()
                .all(|data| !String::from_utf8_lossy(data).contains("fixture-secret"))
        );
        let parsed = backup::try_parse(bytes, &[], false).await.unwrap().unwrap();
        assert_eq!(parsed[0].plugins.len(), 1);
        assert_eq!(
            parsed[0].subscription_url.as_deref(),
            Some("https://example.com/source.zip")
        );
        let empty_catalog = Catalog {
            plugins: vec![unsafe_plugin],
            ..Default::default()
        };
        assert!(backup::build(&packages, &empty_catalog, &state, &selection).is_err());
        assert!(backup::build(&[], &empty_catalog, &state, &Default::default()).is_err());
    }

    #[test]
    fn hashes_detect_script_parameters_and_steps_but_not_flow_enable() {
        let fixture = Fixture::new();
        let action = action("user.dirty", "1.0.0", 1);
        let flow = flow("flow.dirty", "1.0.0", &action);
        fixture.install(
            package("dirty", vec![action.clone()], vec![flow.clone()]),
            &mut fixture.workbench(),
        );
        let owner = fixture.package("dirty");
        assert!(!is_action_locally_modified(&owner, &action));
        let mut changed = action.clone();
        changed.code.push_str("\nfunction extra() {}");
        assert!(is_action_locally_modified(&owner, &changed));
        let mut changed = action;
        changed.inputs = crate::workbench::action_source::parse_action_source(
            "/**\n * @musicdesk-action\n * @inputs [{\"id\":\"track\",\"label\":\"歌曲\",\"kind\":\"text\",\"required\":false}]\n */\nfunction run() {}", None,
        ).unwrap().inputs;
        assert!(is_action_locally_modified(&owner, &changed));
        let mut flow = flow;
        flow.enabled = !flow.enabled;
        assert!(!is_workflow_locally_modified(&owner, &flow));
        flow.steps[0]
            .parameters
            .insert("name".into(), json!("local"));
        assert!(is_workflow_locally_modified(&owner, &flow));
    }

    #[test]
    fn cross_package_takeover_requires_consent_and_moves_the_registry_owner() {
        let fixture = Fixture::new();
        let mut workbench = fixture.workbench();
        let original = action("user.shared", "1.0.0", 1);
        fixture.install(package("old", vec![original], vec![]), &mut workbench);
        let updated = action("user.shared", "2.0.0", 2);
        let preview = fixture.preview(package("new", vec![updated.clone()], vec![]), &workbench);
        assert!(preview.has_cross_package_conflicts);
        assert_eq!(
            preview.items[0].status,
            ImportItemStatus::CrossPackageOwner {
                owner_id: "old".into(),
                owner_name: "Fixture old".into()
            }
        );
        let mut options = ImportOptions::default_from_preview(&preview);
        options.selected_actions.insert(updated.id.clone());
        assert!(
            commit(
                &fixture.backend(),
                preview.clone(),
                &options,
                &mut workbench
            )
            .is_err()
        );
        assert_eq!(fixture.package("old").actions.len(), 1);
        options.allow_takeover = true;
        options.preserve_action_groups = false;
        commit(&fixture.backend(), preview, &options, &mut workbench).unwrap();
        let stored = load_registry_at(&fixture.stores.registry_path).unwrap();
        assert!(!stored.packages.contains_key("old"));
        assert_eq!(
            stored
                .owner(ManagedAssetKind::Action, &updated.id)
                .unwrap()
                .id,
            "new"
        );
        assert_eq!(fixture.workbench().action_history[0].version, "1.0.0");
        assert!(workbench.custom_actions[0].group.is_empty());
    }

    #[test]
    fn catalog_write_failure_rolls_back_workbench_and_registry() {
        let fixture = Fixture::new();
        let backend = fixture.backend();
        backend
            .change_catalog(|catalog| {
                catalog.plugins = (0..64)
                    .map(|index| plugin(&format!("lx.fixture.{index}")))
                    .collect();
                Ok(())
            })
            .unwrap();
        let mut workbench = fixture.workbench();
        let mut parsed = package("limit", vec![action("user.roll_back", "1.0.0", 1)], vec![]);
        parsed.plugins.push(plugin("lx.too_many"));
        let preview = fixture.preview(parsed, &workbench);
        let options = ImportOptions::default_from_preview(&preview);
        assert!(commit(&backend, preview, &options, &mut workbench).is_err());
        assert!(fixture.workbench().custom_actions.is_empty());
        assert_eq!(fixture.workbench(), workbench);
        assert_eq!(backend.catalog().plugins.len(), 64);
        assert!(!fixture.stores.registry_path.exists());
    }

    #[tokio::test]
    async fn market_packages_preview_install_update_and_uninstall_in_isolation() {
        use crate::packages::{format::parse_market_package, market};
        let index =
            market::parse_index(include_bytes!("../../../../market/plugins-index.json")).unwrap();
        let files = [
            include_str!("../../../../plugins/chksz-music-source.js"),
            include_str!(
                "../../../../workflows/playlist-batch-pipeline/playlist-batch-pipeline.mdpkg.json"
            ),
        ];
        assert_eq!(index.plugins.len(), files.len());
        for (mut entry, file) in index.plugins.into_iter().zip(files) {
            let fixture = Fixture::new();
            let mut workbench = fixture.workbench();
            let content = file.replace("\r\n", "\n");
            market::verify_package(&entry, content.as_bytes()).unwrap();
            let parsed =
                parse_market_package(content.clone().into_bytes(), &entry, &workbench.revisions())
                    .await
                    .unwrap();
            assert_eq!(parsed.package_id, entry.id);
            assert!(parsed.subscription_url.is_none());
            let is_source = !parsed.plugins.is_empty();
            let preview = fixture.preview(parsed, &workbench);
            assert!(!fixture.stores.registry_path.exists());
            assert!(fixture.backend().catalog().plugins.is_empty());
            let options = ImportOptions::default_from_preview(&preview);
            commit(&fixture.backend(), preview, &options, &mut workbench).unwrap();
            let installed = fixture.package(&entry.id);
            assert_eq!(installed.version, entry.version);
            assert!(installed.subscription_url.is_none());
            if is_source {
                assert_eq!(fixture.backend().catalog().plugins.len(), 1);
                {
                    let mut catalog = fixture.stores.catalog.lock().unwrap();
                    let plugin = &mut catalog.plugins[0];
                    plugin.enabled = false;
                    plugin.disabled_sub_sources.push("tx".into());
                }
                let updated = content.replacen(&entry.version, "1.1.0", 1);
                entry.version = "1.1.0".into();
                let parsed =
                    parse_market_package(updated.into_bytes(), &entry, &workbench.revisions())
                        .await
                        .unwrap();
                fixture.install(parsed, &mut workbench);
                let catalog = fixture.backend().catalog();
                assert_eq!(catalog.plugins.len(), 1);
                assert_eq!(catalog.plugins[0].version, "1.1.0");
                assert!(!catalog.plugins[0].enabled);
                assert!(
                    catalog.plugins[0]
                        .disabled_sub_sources
                        .iter()
                        .any(|s| s == "tx")
                );
            } else {
                assert!(!installed.workflows.is_empty());
                assert!(!installed.actions.is_empty());
            }
            let result = uninstall(
                &fixture.backend(),
                &entry.id,
                UninstallMode::KeepReferencedAssets,
                &mut workbench,
            )
            .unwrap();
            assert!(result.removed_plugins + result.removed_workflows > 0);
            assert!(fixture.backend().catalog().plugins.is_empty());
            assert!(
                !load_registry_at(&fixture.stores.registry_path)
                    .unwrap()
                    .packages
                    .contains_key(&entry.id)
            );
        }
    }

    #[test]
    fn uninstall_cascades_only_internal_dependencies() {
        let fixture = Fixture::new();
        let mut workbench = fixture.workbench();
        let action = action("user.internal", "1.0.0", 1);
        let mut flow = flow("flow.internal", "1.0.0", &action);
        flow.steps[0]
            .parameters
            .insert("plugin_id".into(), json!("lx.internal:ms"));
        let mut parsed = package("internal", vec![action], vec![flow]);
        parsed.plugins.push(plugin("lx.internal"));
        fixture.install(parsed, &mut workbench);
        let plan = uninstall_plan(
            &fixture.package("internal"),
            &fixture.backend().catalog(),
            &workbench,
        );
        assert!(!plan.has_external_dependencies());
        let result = uninstall(
            &fixture.backend(),
            "internal",
            UninstallMode::KeepReferencedAssets,
            &mut workbench,
        )
        .unwrap();
        assert_eq!(
            (
                result.removed_plugins,
                result.removed_actions,
                result.removed_workflows
            ),
            (1, 1, 1)
        );
        assert!(workbench.custom_actions.is_empty() && workbench.workflows.is_empty());
    }

    #[test]
    fn uninstall_finds_external_action_and_nested_plugin_references() {
        for mode in [
            UninstallMode::KeepReferencedAssets,
            UninstallMode::ForceDeleteAll,
        ] {
            let fixture = Fixture::new();
            let mut workbench = fixture.workbench();
            let kept = action("user.referenced", "1.0.0", 1);
            let unused = action("user.unused", "1.0.0", 1);
            let mut parsed = package(
                "external",
                vec![kept.clone(), unused.clone()],
                vec![flow("flow.owned", "1.0.0", &unused)],
            );
            parsed
                .plugins
                .extend([plugin("lx.kept"), plugin("lx.unused")]);
            fixture.install(parsed, &mut workbench);
            let mut external = flow("flow.unowned", "1.0.0", &kept);
            external.steps[0].parameters.insert(
                "configuration".into(),
                json!({"source_ids":["lx.kept:wy", "lx.kept-other"]}),
            );
            external.steps[0]
                .parameters
                .insert("text".into(), json!("lx.unused"));
            workbench.workflows.push(external);
            fixture.backend().save_workbench(&mut workbench).unwrap();
            let plan = uninstall_plan(
                &fixture.package("external"),
                &fixture.backend().catalog(),
                &workbench,
            );
            assert!(plan.has_external_dependencies());
            assert_eq!(plan.external_action_usages.len(), 1);
            assert_eq!(plan.external_action_usages[0].step_ids, ["first"]);
            assert_eq!(plan.external_plugin_usages.len(), 1);
            assert_eq!(plan.external_plugin_usages[0].plugin_id, "lx.kept");
            let result = uninstall(&fixture.backend(), "external", mode, &mut workbench).unwrap();
            let kept_count = usize::from(mode == UninstallMode::KeepReferencedAssets);
            assert_eq!(result.detached_actions, kept_count);
            assert_eq!(result.kept_plugins, kept_count);
            assert_eq!(result.removed_actions, 2 - kept_count);
            assert_eq!(result.removed_plugins, 2 - kept_count);
            assert_eq!(workbench.workflows[0].id, "flow.unowned");
            assert_eq!(workbench.custom_actions.len(), kept_count);
            let stored = load_registry_at(&fixture.stores.registry_path).unwrap();
            assert!(stored.owner(ManagedAssetKind::Action, &kept.id).is_none());
            assert!(!stored.packages.contains_key("external"));
            if kept_count == 1 {
                let independent = stored.owner(ManagedAssetKind::Plugin, "lx.kept").unwrap();
                assert!(independent.subscription_url.is_none());
                assert_eq!(
                    fixture.backend().catalog().plugins[0].package_id,
                    independent.id
                );
            }
        }
    }

    #[test]
    fn single_plugin_delete_checks_all_workflows_for_explicit_references() {
        let fixture = Fixture::new();
        let mut workbench = fixture.workbench();
        let action = action("user.references", "1.0.0", 1);
        let selected = plugin("lx.selected");
        let mut owned = flow("flow.same-package", "1.0.0", &action);
        owned.steps[0]
            .parameters
            .insert("source_id".into(), json!("lx.selected"));
        let mut second_step = owned.steps[0].clone();
        second_step.id = "second".into();
        second_step.parameters = json!({"config":{"plugins":{"lx.selected:qq": true}}})
            .as_object()
            .unwrap()
            .clone();
        owned.steps.push(second_step);
        let mut bundle = package("with-plugin", vec![action.clone()], vec![owned]);
        bundle
            .plugins
            .extend([selected.clone(), plugin("lx.neighbor")]);
        fixture.install(bundle, &mut workbench);

        let mut unrelated = flow("flow.unrelated", "1.0.0", &action);
        unrelated.steps[0].parameters =
            json!({"source_ids":["lx.selected-other"],"text":"lx.selected"})
                .as_object()
                .unwrap()
                .clone();
        workbench.workflows.push(unrelated);
        let usages = analyze_plugin_delete_usages(&selected, &workbench);
        assert_eq!(usages.len(), 1);
        assert_eq!(usages[0].workflow_id, "flow.same-package");
        assert_eq!(usages[0].step_ids, ["first", "second"]);
        assert!(analyze_plugin_delete_usages(&plugin("lx.neighbor"), &workbench).is_empty());
        assert_eq!(fixture.package("with-plugin").plugin_ids.len(), 2);

        delete_plugin(&fixture.backend(), &selected.id).unwrap();
        assert_eq!(fixture.package("with-plugin").plugin_ids, ["lx.neighbor"]);
        assert_eq!(fixture.backend().catalog().plugins[0].id, "lx.neighbor");
        assert_eq!(fixture.workbench().workflows[0].id, "flow.same-package");
    }

    #[test]
    fn single_plugin_subscription_updates_catalog_and_registry() {
        let fixture = Fixture::new();
        let backend = fixture.backend();
        let mut original = plugin("lx.subscribed");
        original.subscription = Some("https://example.invalid/old.js".into());
        original.checked_at = 123;
        original.last_error = Some("old address failed".into());
        let package_id = original.group_key();
        backend
            .change_catalog(|catalog| {
                catalog.plugins.push(original.clone());
                Ok(())
            })
            .unwrap();
        lock(backend.registry())
            .sync_tokens
            .insert(package_id.clone(), 1);

        for change in [
            PluginSubscriptionChange::Address(" https://example.invalid/new.js ".into()),
            PluginSubscriptionChange::AutoUpdate(true),
            PluginSubscriptionChange::IntervalHours(48),
        ] {
            update_plugin_subscription(&backend, &original.id, change).unwrap();
        }
        assert!(
            !lock(backend.registry())
                .sync_tokens
                .contains_key(&package_id)
        );
        let saved = fixture.package(&package_id);
        let catalog = backend.catalog();
        let updated = &catalog.plugins[0];
        assert_eq!(
            saved.subscription_url.as_deref(),
            Some("https://example.invalid/new.js")
        );
        assert_eq!(saved.subscription_url, updated.subscription);
        assert!(saved.auto_update && updated.auto_update);
        assert_eq!((saved.interval_hours, updated.interval_hours), (48, 48));
        assert_eq!((saved.checked_at, updated.checked_at), (0, 0));
        assert!(saved.last_error.is_none() && updated.last_error.is_none());

        assert!(
            update_plugin_subscription(
                &backend,
                &original.id,
                PluginSubscriptionChange::IntervalHours(0)
            )
            .is_err()
        );
        assert!(
            update_plugin_subscription(
                &backend,
                &original.id,
                PluginSubscriptionChange::Address("file:///example.js".into())
            )
            .is_err()
        );
        assert_eq!(fixture.package(&package_id), saved);

        backend
            .change_catalog(|catalog| {
                catalog.plugins[0].subscription =
                    Some("https://example.invalid/catalog-only.js".into());
                Ok(())
            })
            .unwrap();
        update_plugin_subscription(
            &backend,
            &original.id,
            PluginSubscriptionChange::IntervalHours(36),
        )
        .unwrap();
        let saved = fixture.package(&package_id);
        assert_eq!(
            saved.subscription_url.as_deref(),
            Some("https://example.invalid/catalog-only.js")
        );
        assert_eq!(saved.interval_hours, 36);

        backend
            .change_catalog(|catalog| {
                let mut peer = original.clone();
                peer.id = "lx.peer".into();
                peer.package_id.clone_from(&package_id);
                catalog.plugins.push(peer);
                Ok(())
            })
            .unwrap();
        assert!(
            update_plugin_subscription(
                &backend,
                &original.id,
                PluginSubscriptionChange::AutoUpdate(false)
            )
            .is_err()
        );
        assert_eq!(fixture.package(&package_id), saved);
        assert!(backend.catalog().plugins[0].auto_update);
    }

    fn read_request(stream: &mut TcpStream) -> String {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        request
    }

    fn respond(mut stream: TcpStream, status: &str, body: &[u8]) {
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
        stream.write_all(body).unwrap();
    }

    fn listener() -> (TcpListener, String) {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!(
            "http://{}/feed/package.mdpk",
            listener.local_addr().unwrap()
        );
        (listener, url)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lyrico_local_update_follows_one_id_and_preserves_policy_across_catalog_redirects() {
        const ID: &str = "com.fixture.single";
        let fixture = Fixture::new();
        let backend = fixture.backend();
        let (listener, url) = listener();
        let manifest = json!({
            "id":ID,"name":"Fixture","versionName":"1.0","versionCode":2,
            "apiVersion":5,"minHostApiVersion":4,"capabilities":["searchSongs","getLyrics"],
            "updateUrl":url
        });
        let mut local = package("single.lyrico", vec![], vec![]);
        local.source_kind = PackageSourceKind::LyricoBundle;
        local.plugins.push(
            install::make_pub(
                Kind::Lyrico,
                manifest.clone(),
                "function searchSongs(){return []} function getLyrics(){return []}".into(),
                None,
            )
            .unwrap(),
        );
        fixture.install(local, &mut fixture.workbench());
        assert!(fixture.package("single.lyrico").subscription_url.is_none());
        backend
            .change_catalog(|catalog| {
                let plugin = &mut catalog.plugins[0];
                plugin.custom_name = Some("自定义名称".into());
                plugin.enabled = false;
                plugin.disabled_capabilities = vec!["getLyrics".into()];
                Ok(())
            })
            .unwrap();
        update_plugin_subscription(&backend, ID, PluginSubscriptionChange::Address(url.clone()))
            .unwrap();
        let server = thread::spawn(move || {
            for code in [3, 2] {
                let mut updated = manifest.clone();
                updated["versionCode"] = json!(code);
                let bytes = crate::packages::format::write_zip([
                    ("manifest.json".to_owned(), serde_json::to_vec(&updated).unwrap()),
                    ("source.js".to_owned(), format!("// build {code}\nfunction searchSongs(){{return []}} function getLyrics(){{return []}}").into_bytes()),
                ].into_iter().collect()).unwrap();
                let entry = json!({"id":ID, "name":"Fixture", "versionName":"1.0", "versionCode":code,
                    "apiVersion":5,"minHostApiVersion":4, "size":bytes.len(),
                    "sha256":hex::encode(Sha256::digest(&bytes)), "downloadUrl":"./single.zip"});
                let mut other = entry.clone();
                other["id"] = json!("com.fixture.unrelated");
                other["downloadUrl"] = json!("./unrelated.zip");
                let doc = serde_json::to_vec(&json!({"schemaVersion":1,"plugins":[other,entry]}))
                    .unwrap();
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request(&mut stream).starts_with("GET /feed/package.mdpk "));
                respond(stream, "302 Found\r\nLocation: /release/catalog.json", b"");
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request(&mut stream).starts_with("GET /release/catalog.json "));
                respond(stream, "200 OK", &doc);
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request(&mut stream).starts_with("GET /release/single.zip "));
                respond(stream, "200 OK", &bytes);
            }
        });
        for count in [1, 0] {
            let update = update_with(&backend, "single.lyrico", false, true)
                .await
                .unwrap();
            assert!(update.error.is_none(), "{:?}", update.error);
            assert_eq!(update.updated_plugins, count);
            let registry = fixture.package("single.lyrico");
            assert_eq!(registry.subscription_url.as_deref(), Some(url.as_str()));
            assert_eq!(registry.plugin_ids, [ID]);
            assert_eq!(registry.pending_local_conflicts.len(), 1 - count);
            let catalog = backend.catalog();
            assert_eq!(catalog.plugins.len(), 1);
            let saved = &catalog.plugins[0];
            assert_eq!(saved.manifest["versionCode"], 3);
            assert_eq!(saved.custom_name.as_deref(), Some("自定义名称"));
            assert_eq!(saved.disabled_capabilities, ["getLyrics"]);
            assert!(!saved.enabled);
        }
        server.join().unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn subscription_updates_history_tracks_dirty_and_removed_assets_then_force_overwrites() {
        let fixture = Fixture::new();
        let mut workbench = fixture.workbench();
        let (listener, url) = listener();
        let clean = action("user.clean", "1.0.0", 1);
        let dirty = action("user.dirty", "1.0.0", 1);
        let removed = action("user.removed", "1.0.0", 1);
        let mut installed = package(
            "subscription",
            vec![clean.clone(), dirty.clone(), removed.clone()],
            vec![flow("flow.synced", "1.0.0", &clean)],
        );
        installed.subscription_url = Some(url);
        fixture.install(installed, &mut workbench);
        workbench
            .custom_actions
            .iter_mut()
            .find(|action| action.id == dirty.id)
            .unwrap()
            .description = "local work".into();
        workbench.workflows[0].enabled = false;
        fixture.backend().save_workbench(&mut workbench).unwrap();

        let clean_v2 = action("user.clean", "2.0.0", 2);
        let dirty_v2 = action("user.dirty", "2.0.0", 2);
        let added = action("user.added", "1.0.0", 3);
        let upstream_flow = flow("flow.synced", "2.0.0", &clean_v2);
        let added_bytes = serde_json::to_vec(&added).unwrap();
        let hash = hex::encode(Sha256::digest(&added_bytes));
        let manifest = serde_json::to_vec(&json!({
            "format":MDPKG_FORMAT,"schema_version":1,"package":{"id":"subscription","name":"Upstream","version":"2.0.0"},
            "actions":[{"action":clean_v2},{"action":dirty_v2},{"url":"added.json","sha256":hash}], "workflows":[{"workflow":upstream_flow}]
        })).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request(&mut stream).starts_with("GET /feed/package.mdpk "));
                respond(stream, "200 OK", &manifest);
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request(&mut stream).starts_with("GET /feed/added.json "));
                respond(stream, "200 OK", &added_bytes);
            }
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            respond(stream, "503 Service Unavailable", b"{}");
        });
        let backend = fixture.backend();
        let first = update_with(&backend, "subscription", false, false)
            .await
            .unwrap();
        assert!(first.error.is_none(), "{:?}", first.error);
        assert_eq!(
            (
                first.updated_actions,
                first.updated_workflows,
                first.skipped_local_modifications,
                first.upstream_removed
            ),
            (2, 1, 1, 1)
        );
        let stored = fixture.package("subscription");
        assert_eq!(stored.pending_local_conflicts[0].asset_id, dirty.id);
        assert!(
            stored
                .actions
                .iter()
                .find(|record| record.id == removed.id)
                .unwrap()
                .upstream_removed
        );
        let current = fixture.workbench();
        assert!(
            current
                .action_history
                .iter()
                .any(|revision| revision == &clean)
        );
        assert!(
            current
                .custom_actions
                .iter()
                .any(|action| action == &removed)
        );
        assert!(current.custom_actions.iter().any(|action| action == &added));
        assert!(
            current
                .custom_actions
                .iter()
                .any(|action| action.id == dirty.id && action.description == "local work")
        );
        assert!(!current.workflows[0].enabled);
        assert_eq!(current.workflows[0].version, "2.0.0");

        let forced = update_with(&backend, "subscription", true, false)
            .await
            .unwrap();
        assert!(forced.error.is_none(), "{:?}", forced.error);
        assert_eq!(forced.updated_actions, 1);
        assert!(
            fixture
                .package("subscription")
                .pending_local_conflicts
                .is_empty()
        );
        assert!(
            fixture
                .workbench()
                .custom_actions
                .iter()
                .any(|action| action == &dirty_v2)
        );
        let failed = update_with(&backend, "subscription", false, false)
            .await
            .unwrap();
        assert!(failed.error.unwrap().contains("503"));
        let stored = fixture.package("subscription");
        assert!(stored.last_error.unwrap().contains("503"));
        assert!(stored.checked_at > 0);
        assert!(
            fixture
                .workbench()
                .custom_actions
                .iter()
                .any(|action| action == &dirty_v2)
        );
        server.join().unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn updating_an_uninstalled_package_cannot_revive_it() {
        let fixture = Fixture::new();
        let mut workbench = fixture.workbench();
        let (listener, url) = listener();
        let action_v1 = action("user.race", "1.0.0", 1);
        let mut parsed = package("race", vec![action_v1], vec![]);
        parsed.subscription_url = Some(url);
        fixture.install(parsed, &mut workbench);
        let (connected, observed) = tokio::sync::oneshot::channel();
        let (reply, release) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            connected.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(8)).unwrap();
            let body = serde_json::to_vec(&json!({"format":MDPKG_FORMAT,"schema_version":1,"package":{"id":"race"},"actions":[{"action":action("user.race","2.0.0",2)}]})).unwrap();
            respond(stream, "200 OK", &body);
        });
        let backend = fixture.backend();
        let update = update_with(&backend, "race", false, false);
        let remove = async {
            tokio::time::timeout(Duration::from_secs(8), observed)
                .await
                .unwrap()
                .unwrap();
            uninstall(
                &backend,
                "race",
                UninstallMode::ForceDeleteAll,
                &mut workbench,
            )
            .unwrap();
            reply.send(()).unwrap();
        };
        let (result, ()) = tokio::join!(update, remove);
        assert_eq!(result.unwrap().updated_actions, 0);
        assert!(
            !load_registry_at(&fixture.stores.registry_path)
                .unwrap()
                .packages
                .contains_key("race")
        );
        assert!(fixture.workbench().custom_actions.is_empty());
        assert!(update_with(&backend, "race", true, false).await.is_err());
        server.join().unwrap();
    }

    #[test]
    fn historical_catalog_migrates_package_identity_members_and_policy() {
        let fixture = Fixture::new();
        let mut historical = plugin("lx.legacy");
        historical.package_id = "original-package".into();
        historical.package_name = "历史来源包".into();
        historical.subscription = Some("https://example.invalid/latest.js".into());
        historical.auto_update = true;
        historical.interval_hours = 36;
        let mut second = historical.clone();
        second.id = "lx.legacy.second".into();
        let catalog = Catalog {
            plugins: vec![historical, second],
            ..Default::default()
        };
        let mut registry = lock(&fixture.stores.registry);
        for _ in 0..2 {
            migrate(&mut registry, &fixture.stores.registry_path, &catalog).unwrap();
        }
        let stored = fixture.package("original-package");
        assert_eq!(stored.display_name(), "历史来源包");
        assert!(stored.auto_update);
        assert_eq!(stored.interval_hours, 36);
        assert_eq!(stored.plugin_ids, ["lx.legacy", "lx.legacy.second"]);
    }
}
