use super::{
    ActionImplementation, CustomAction, ExecutionReport, InputKind, PreviewRow, WorkFilePolicy,
    Workflow, WorkflowStep, collect_workspace_files, copy_create_new, path_key, resolve_action,
    resolve_script_value, resolve_step, run_script_instruction, substitute_references_deep,
    track_context,
};
use super::{
    ActionPermission,
    system_actions::{self, SystemAction},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata},
    future::Future,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::SystemTime,
};

#[derive(Clone, Default)]
pub(crate) struct RunResources {
    reads: HashSet<String>,
    writes: HashSet<String>,
}

impl RunResources {
    pub(super) fn conflicts(&self, other: &Self) -> bool {
        !self.writes.is_disjoint(&other.reads)
            || !self.writes.is_disjoint(&other.writes)
            || !self.reads.is_disjoint(&other.writes)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: SystemTime,
    identity: FileIdentity,
}

impl FileStamp {
    fn from_metadata(metadata: &Metadata) -> Result<Self> {
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            identity: FileIdentity::from_metadata(metadata),
        })
    }

    fn read(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)
            .with_context(|| format!("无法读取源文件：{}", path.display()))?;
        if !metadata.is_file() || is_link(&metadata) {
            bail!("源路径不是普通文件：{}", path.display());
        }
        Self::from_metadata(&metadata)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileIdentity {
    created: Option<SystemTime>,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

impl FileIdentity {
    fn from_metadata(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            created: metadata.created().ok(),
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
        }
    }
}

pub(super) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

struct PathAnchor {
    ancestor: PathBuf,
    identity: FileIdentity,
    key: String,
}

impl PathAnchor {
    fn read(path: &Path) -> Result<Self> {
        let absolute = std::path::absolute(path)?;
        let mut ancestor = absolute.parent().context("目标缺少上级目录")?;
        let mut missing = Vec::new();
        let (mut resolved, identity) = loop {
            match fs::symlink_metadata(ancestor) {
                Ok(metadata) => {
                    if !metadata.is_dir() || is_link(&metadata) {
                        bail!("上级路径不是普通目录：{}", ancestor.display());
                    }
                    break (
                        fs::canonicalize(ancestor)?,
                        FileIdentity::from_metadata(&metadata),
                    );
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    missing.push(ancestor.file_name().context("目标上级目录不存在")?);
                    ancestor = ancestor.parent().context("目标上级目录不存在")?;
                }
                Err(error) => return Err(error.into()),
            }
        };
        resolved.extend(missing.into_iter().rev());
        resolved.push(absolute.file_name().context("缺少文件名")?);
        Ok(Self {
            ancestor: ancestor.to_owned(),
            identity,
            key: path_key(&resolved),
        })
    }

    fn check(&self, path: &Path) -> Result<()> {
        let current = Self::read(path)?;
        let metadata = fs::symlink_metadata(&self.ancestor)?;
        if current.key != self.key
            || is_link(&metadata)
            || self.identity != FileIdentity::from_metadata(&metadata)
        {
            bail!("目录在预览后发生变化：{}", path.display());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct PlaylistTrack {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
}

impl PlaylistTrack {
    pub(super) fn preview_path(
        &self,
        directory: &Path,
        quality: &str,
        platform: Option<&str>,
        settings: &crate::settings::AppSettings,
    ) -> PathBuf {
        let song = super::song_from_value(&serde_json::json!({
            "title": self.title,
            "artist": self.artist,
            "album": self.album,
            "platform": platform,
        }));
        super::preview_download_path(directory, &song, quality, settings)
    }
}

#[derive(Default)]
pub(crate) struct RunProgress {
    pub(crate) completed: AtomicUsize,
    pub(crate) total: AtomicUsize,
    pub(crate) cancelled: std::sync::atomic::AtomicBool,
    stage: Mutex<String>,
}

impl RunProgress {
    pub(crate) fn set_stage(&self, text: impl Into<String>) {
        if let Ok(mut guard) = self.stage.lock() {
            *guard = text.into();
        }
    }

    pub(crate) fn stage(&self) -> String {
        self.stage
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct RunStep {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) action_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) action_version: String,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Low => "低风险",
            Self::Medium => "中风险",
            Self::High => "高风险",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ReviewedPermission {
    pub(super) step: RunStep,
    pub(super) risk: Risk,
    pub(super) detail: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ExecutionGrant {
    review: Vec<ReviewedPermission>,
    commands: Vec<SystemAction>,
    script_programs: HashMap<String, Vec<SystemAction>>,
}

enum SystemPhaseStep {
    Native(RunStep, SystemAction),
    Script(WorkflowStep, Box<CustomAction>),
}

fn permission_risk(permission: ActionPermission) -> Risk {
    match permission {
        ActionPermission::ExternalProgram | ActionPermission::SystemControl => Risk::High,
        ActionPermission::FileWrite
        | ActionPermission::MetadataWrite
        | ActionPermission::Network => Risk::Medium,
        ActionPermission::MetadataRead | ActionPermission::FileRead => Risk::Low,
    }
}

fn implementation_permissions(action: &CustomAction) -> Vec<(Risk, &'static str)> {
    let mut items = action
        .permissions
        .iter()
        .map(|permission| (permission_risk(*permission), permission.label()))
        .collect::<Vec<_>>();
    let inferred = match action.implementation {
        ActionImplementation::Rename { .. } => Some((Risk::Medium, "重命名文件")),
        ActionImplementation::Move { .. } => Some((Risk::Medium, "移动文件")),
        ActionImplementation::Copy { .. } => Some((Risk::Medium, "复制到磁盘")),
        ActionImplementation::DirectorySnapshot => Some((Risk::Low, "读取目录快照")),
        ActionImplementation::FilterAudio => Some((Risk::Low, "读取音频属性")),
        ActionImplementation::ParsePlaylist => Some((Risk::Medium, "读取在线或本地歌单")),
        ActionImplementation::DownloadTracks => Some((Risk::Medium, "下载并写入音频文件")),
        ActionImplementation::AutoMatch => Some((Risk::Medium, "联网查找并写入标签、封面或歌词")),
        ActionImplementation::RunProgram => Some((Risk::High, "运行外部程序")),
        ActionImplementation::PowerOperation => Some((Risk::High, "系统电源操作")),
        ActionImplementation::Script { .. } | ActionImplementation::Unsupported => None,
    };
    if let Some(item) = inferred
        && !items.contains(&item)
    {
        items.push(item);
    }
    for capability in action
        .required_capabilities
        .iter()
        .flatten()
        .map(String::as_str)
    {
        let item = match capability {
            "fs_write" | "move" | "rename" | "copy" => (Risk::Medium, "磁盘写入、移动或重命名"),
            "tags_write" | "lyrics" | "cover" => (Risk::Medium, "标签、歌词或封面操作"),
            "http" | "search" => (Risk::Medium, "发起网络请求"),
            "fs_read" | "fs_scan" | "tags_read" | "path" => (Risk::Low, "只读文件或路径查询"),
            "run_program" => (Risk::High, "运行外部程序"),
            "shutdown" => (Risk::High, "系统电源操作"),
            _ => continue,
        };
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items
}

pub(super) fn declared_permissions(
    flow: &Workflow,
    actions: &[CustomAction],
) -> Vec<ReviewedPermission> {
    let mut permissions = Vec::new();
    for step in flow.steps.iter().filter(|step| step.enabled) {
        if let Some(action) = resolve_action(step, actions) {
            let step = RunStep::new(step, action);
            permissions.extend(implementation_permissions(action).into_iter().map(
                |(risk, detail)| ReviewedPermission {
                    step: step.clone(),
                    risk,
                    detail: detail.to_owned(),
                },
            ));
        }
    }
    permissions
}

fn script_requests_program(action: &CustomAction) -> bool {
    matches!(action.implementation, ActionImplementation::Script { .. })
        && action
            .required_capabilities
            .iter()
            .flatten()
            .any(|capability| capability == "run_program")
}

impl RunStep {
    fn new(step: &WorkflowStep, action: &CustomAction) -> Self {
        Self {
            id: step.id.clone(),
            name: action.name.clone(),
            action_id: step.action_id.clone(),
            action_version: action.version.clone(),
        }
    }
}

impl std::fmt::Display for RunStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.action_version.is_empty() {
            write!(formatter, "步骤「{}」（{}）", self.name, self.action_id)
        } else {
            write!(
                formatter,
                "步骤「{}」（{} v{}）",
                self.name, self.action_id, self.action_version
            )
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct RunLogEntry {
    pub(super) step: Option<RunStep>,
    pub(super) path: PathBuf,
    pub(super) message: String,
    pub(super) failed: bool,
}

impl RunLogEntry {
    pub(super) fn from_error(path: &Path, error: &anyhow::Error) -> Self {
        Self {
            step: error.downcast_ref::<RunStep>().cloned(),
            path: path.to_owned(),
            message: format!("{error:#}"),
            failed: true,
        }
    }

    fn for_step(step: &RunStep, path: &Path, message: String) -> Self {
        Self {
            step: Some(step.clone()),
            path: path.to_owned(),
            message,
            failed: false,
        }
    }

    pub(super) fn detail(&self) -> String {
        let mut parts = Vec::new();
        if let Some(step) = &self.step {
            parts.push(step.to_string());
        }
        if !self.path.as_os_str().is_empty() {
            parts.push(format!("文件 · {}", self.path.display()));
        }
        parts.push(self.message.clone());
        parts.join("\n")
    }
}

impl PreviewRow {
    fn add_error(&mut self, path: &Path, error: anyhow::Error) {
        let entry = RunLogEntry::from_error(path, &error);
        self.error = Some(entry.message.clone());
        self.log.push(entry);
    }

    pub(super) fn log_entries(&self) -> Vec<RunLogEntry> {
        if !self.log.is_empty() {
            return self.log.clone();
        }
        self.error
            .as_ref()
            .map(|error| RunLogEntry {
                step: None,
                path: self.source.clone(),
                message: error.clone(),
                failed: true,
            })
            .into_iter()
            .collect()
    }
}

#[derive(Debug)]
pub(super) struct RunPreflightError(pub(super) Vec<RunLogEntry>);

impl std::fmt::Display for RunPreflightError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(entry) = self.0.first() {
            write!(formatter, "预检失败 · {}", entry.detail())
        } else {
            formatter.write_str("预检失败")
        }
    }
}

impl std::error::Error for RunPreflightError {}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RunHistoryEntry {
    pub(super) run_id: String,
    pub(crate) workflow_id: String,
    pub(crate) workflow_name: String,
    pub(crate) timestamp: u64,
    flow_id: String,
    flow_name: String,
    at: u64,
    pub(crate) succeeded: usize,
    pub(crate) skipped: usize,
    pub(crate) failed: usize,
    pub(super) entries: Vec<RunLogEntry>,
    errors: Vec<String>,
}

impl RunHistoryEntry {
    fn parse(line: &str) -> Option<Self> {
        let mut entry: Self = serde_json::from_str(line).ok()?;
        if entry.run_id.is_empty() {
            use sha2::{Digest, Sha256};
            entry.run_id = format!("legacy-{:x}", Sha256::digest(line.as_bytes()));
        }
        if entry.workflow_id.is_empty() {
            entry.workflow_id = std::mem::take(&mut entry.flow_id);
        }
        if entry.workflow_name.is_empty() {
            entry.workflow_name = std::mem::take(&mut entry.flow_name);
        }
        if entry.timestamp == 0 {
            entry.timestamp = entry.at;
        }
        if entry.entries.is_empty() {
            entry.entries = entry
                .errors
                .drain(..)
                .map(|message| RunLogEntry {
                    step: None,
                    path: PathBuf::new(),
                    message,
                    failed: true,
                })
                .collect();
        }
        Some(entry)
    }
}

pub(super) fn run_log_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("workbench-runs.jsonl")
}

pub(crate) fn clear_run_history_at(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("无法清空运行历史：{}", path.display())),
    }
}

pub(crate) fn clear_run_history() -> Result<()> {
    clear_run_history_at(&run_log_path())
}

pub(super) fn load_run_history(limit: usize) -> Result<Vec<RunHistoryEntry>> {
    load_run_history_at(&run_log_path(), limit)
}

pub(super) fn load_run_history_at(path: &Path, limit: usize) -> Result<Vec<RunHistoryEntry>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    const BYTE_LIMIT: u64 = 16 * 1024 * 1024;
    let start = file.metadata()?.len().saturating_sub(BYTE_LIMIT + 1);
    file.seek(SeekFrom::Start(start.saturating_sub(1)))?;
    let mut bytes = Vec::new();
    file.take(BYTE_LIMIT + 2).read_to_end(&mut bytes)?;
    let data = if start == 0 {
        &bytes[..]
    } else {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(&[][..], |index| &bytes[index + 1..])
    };
    Ok(data
        .rsplit(|byte| *byte == b'\n')
        .filter_map(|line| {
            std::str::from_utf8(line)
                .ok()
                .and_then(RunHistoryEntry::parse)
        })
        .take(limit)
        .collect())
}

fn block_on_runtime<Output>(future: impl Future<Output = Result<Output>>) -> Result<Output> {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(future),
        Err(_) => tokio::runtime::Runtime::new()?.block_on(future),
    }
}

pub(super) struct PlannedOperation {
    pub(super) target: PathBuf,
    pub(super) move_source: bool,
    anchor: PathAnchor,
    step: RunStep,
}

pub(super) struct PlannedAutoMatch {
    pub(super) scope: String,
    pub(super) overwrite: String,
    pub(super) embed_lyrics: bool,
    pub(super) save_lrc: bool,
}

pub(super) struct PlannedScriptStep {
    step: RunStep,
    pub(super) action: CustomAction,
    pub(super) parameters: Map<String, Value>,
    pub(super) flow_inputs: Map<String, Value>,
}

pub(super) struct PlannedFile {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    pub(super) operations: Vec<PlannedOperation>,
    pub(super) auto_matches: Vec<(RunStep, PlannedAutoMatch)>,
    pub(super) script_steps: Vec<PlannedScriptStep>,
    pub(super) filtered_out: bool,
    pub(super) steps: Vec<(String, Option<usize>)>,
    source_anchor: PathAnchor,
    source_stamp: FileStamp,
}

#[derive(Clone, Debug)]
pub(super) struct PlannedDownloadStage {
    step: RunStep,
    pub(super) output_dir: PathBuf,
    pub(super) quality: String,
    pub(super) platform: Option<String>,
    pub(super) allow_downgrade: bool,
    pub(super) skip_existing: bool,
    pub(super) size_policy: Option<crate::domain::SizeSelectionPolicy>,
    pub(super) parallelism: Option<usize>,
}

#[derive(Default)]
pub(super) struct RunPlan {
    pub(super) rows: Vec<PreviewRow>,
    pub(super) files: Vec<PlannedFile>,
    pub(super) resources: RunResources,
    pub(super) snapshot: Option<(PathBuf, usize)>,
    pub(super) playlist_tracks: Vec<PlaylistTrack>,
    pub(super) download_stage: Option<PlannedDownloadStage>,
    pub(super) downstream_steps: Vec<(WorkflowStep, CustomAction)>,
    pub(super) pipeline_scripts: Vec<(WorkflowStep, CustomAction, Value)>,
    pub(super) flow_inputs: Map<String, Value>,
    pub(super) files_ignored: usize,
    pub(super) operation_count: usize,
    pub(super) permissions: Vec<ReviewedPermission>,
    pub(super) file_step_parallelism: Option<usize>,
    system_phase: Vec<SystemPhaseStep>,
    script_programs: HashMap<String, Vec<SystemAction>>,
}

fn resolve_step_with_outputs(
    step: &WorkflowStep,
    action: &CustomAction,
    inputs: &Map<String, Value>,
    step_outputs: &HashMap<String, Value>,
) -> Result<WorkflowStep> {
    let mut step_with_values = step.clone();
    for (param_id, val) in step.parameters.clone() {
        if let Some((from_step, from_out)) = super::draft::step_output_binding(&val)
            && let Some(upstream) = step_outputs
                .get(from_step)
                .and_then(|obj| obj.get(from_out))
        {
            let kind = action
                .inputs
                .iter()
                .find(|i| i.id == param_id)
                .map(|i| i.kind);
            let coerced = match kind {
                Some(InputKind::Text | InputKind::Url | InputKind::File | InputKind::Folder)
                    if !upstream.is_string() =>
                {
                    if let Some(arr) = upstream.as_array() {
                        Value::String(
                            arr.iter()
                                .filter_map(|v| {
                                    v.as_str().map(str::to_owned).or_else(|| {
                                        v.get("title").and_then(Value::as_str).map(|t| {
                                            let a = v
                                                .get("artist")
                                                .and_then(Value::as_str)
                                                .unwrap_or("");
                                            format!("{a} - {t}")
                                        })
                                    })
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )
                    } else {
                        Value::String(upstream.to_string())
                    }
                }
                _ => upstream.clone(),
            };
            step_with_values.parameters.insert(param_id, coerced);
        }
    }
    resolve_step(&step_with_values, action, inputs)
}

impl RunPlan {
    fn record_script_effects(&mut self, step: &RunStep, effects: Vec<super::host_api::Effect>) {
        for effect in effects {
            let risk = if let Some(program) = effect.program {
                let programs = self.script_programs.entry(step.id.clone()).or_default();
                if !programs.contains(&program) {
                    programs.push(program);
                }
                Risk::High
            } else {
                Risk::Medium
            };
            let item = ReviewedPermission {
                step: step.clone(),
                risk,
                detail: effect.detail,
            };
            if !self.permissions.contains(&item) {
                self.permissions.push(item);
            }
        }
    }

    pub(super) fn sample(row: PreviewRow) -> Self {
        Self {
            rows: vec![row],
            ..Self::default()
        }
    }

    pub(super) fn requires_review(&self) -> bool {
        self.permissions
            .iter()
            .any(|item| item.risk >= Risk::Medium)
    }

    pub(super) fn high_risk(&self) -> bool {
        self.permissions.iter().any(|item| item.risk == Risk::High) || !self.system_phase.is_empty()
    }

    pub(super) fn grant(&self, explicitly_confirmed: bool) -> Option<ExecutionGrant> {
        if !self.executable() || self.high_risk() && !explicitly_confirmed {
            return None;
        }
        Some(ExecutionGrant {
            review: self.permissions.clone(),
            script_programs: self.script_programs.clone(),
            commands: self
                .system_phase
                .iter()
                .filter_map(|step| match step {
                    SystemPhaseStep::Native(_, action) => Some(action.clone()),
                    _ => None,
                })
                .collect(),
        })
    }

    pub(super) fn matches_grant(&self, grant: &ExecutionGrant) -> bool {
        self.grant(true).as_ref() == Some(grant)
    }

    fn check_execution_grant(&self, grant: Option<&ExecutionGrant>) -> Result<()> {
        if self.high_risk() && !grant.is_some_and(|grant| self.matches_grant(grant)) {
            bail!("此运行包含高风险操作，请在权限审查中明确授权当前预检结果");
        }
        Ok(())
    }

    pub(super) fn prepare(
        files: &[PathBuf],
        flow: &Workflow,
        actions: &[CustomAction],
        inputs: &Map<String, Value>,
    ) -> Self {
        let permissions = declared_permissions(flow, actions);
        match Self::prepare_inner(files, flow, actions, inputs, permissions.clone()) {
            Ok(plan) => plan,
            Err(error) => Self {
                rows: vec![PreviewRow::from_error(PathBuf::new(), error)],
                permissions,
                ..Self::default()
            },
        }
    }

    fn prepare_inner(
        files: &[PathBuf],
        flow: &Workflow,
        actions: &[CustomAction],
        inputs: &Map<String, Value>,
        permissions: Vec<ReviewedPermission>,
    ) -> Result<Self> {
        let use_work_files = flow.work_file_policy() != WorkFilePolicy::None;
        let has_work_files = use_work_files && !files.is_empty();
        let mut sources: Vec<_> = files
            .iter()
            .filter(|path| use_work_files && crate::domain::supported_audio_path(path))
            .cloned()
            .collect();
        if flow.work_file_policy() == WorkFilePolicy::Required && sources.is_empty() {
            bail!("请先在工作文件中选择音频文件");
        }
        let mut plan = Self {
            flow_inputs: inputs.clone(),
            permissions,
            files_ignored: if use_work_files {
                files.len() - sources.len()
            } else {
                0
            },
            ..Self::default()
        };
        let mut object_steps = Vec::new();
        let mut has_playlist_or_download = false;
        let mut step_outputs: HashMap<String, Value> = HashMap::new();
        for (index, step) in flow.steps.iter().filter(|step| step.enabled).enumerate() {
            let action = resolve_action(step, actions)
                .context("未找到动作")
                .with_context(|| RunStep {
                    id: step.id.clone(),
                    name: step.action_id.clone(),
                    action_id: step.action_id.clone(),
                    action_version: step.action_version.clone(),
                })?;
            let step_info = RunStep::new(step, action);
            if let Some(reason) = super::action_block_reason(action) {
                return Err(anyhow::anyhow!("{reason}").context(step_info));
            }
            (|| -> Result<()> {
                if matches!(
                    action.implementation,
                    ActionImplementation::RunProgram | ActionImplementation::PowerOperation
                ) {
                    if step
                        .parameters
                        .values()
                        .any(|value| super::draft::step_output_binding(value).is_some())
                    {
                        bail!("系统动作参数必须在权限审查时确定。可使用运行输入或固定值");
                    }
                    if plan.system_phase.iter().any(|step| {
                        matches!(step, SystemPhaseStep::Native(_, SystemAction::Power { .. }))
                    }) {
                        bail!("系统电源操作必须是最后一步");
                    }
                    let resolved = resolve_step(step, action, inputs)?;
                    let command =
                        system_actions::prepare(&action.implementation, &resolved, inputs)?;
                    let detail = command.preview();
                    plan.permissions.push(ReviewedPermission {
                        step: step_info.clone(),
                        risk: Risk::High,
                        detail: detail.clone(),
                    });
                    plan.rows.push(PreviewRow::success(
                        PathBuf::from(&action.name),
                        Some(PathBuf::from(detail)),
                    ));
                    plan.system_phase
                        .push(SystemPhaseStep::Native(step_info.clone(), command));
                    plan.operation_count += 1;
                    return Ok(());
                }
                if !plan.system_phase.is_empty() {
                    if plan.system_phase.iter().any(|step| {
                        matches!(step, SystemPhaseStep::Native(_, SystemAction::Power { .. }))
                    }) {
                        bail!("系统电源操作必须是最后一步");
                    }
                    if !matches!(action.implementation, ActionImplementation::Script { .. })
                        || matches!(
                            action.target,
                            super::ActionTarget::AudioFile | super::ActionTarget::MusicLibrary
                        )
                    {
                        bail!(
                            "运行外部程序后的步骤必须是流程级脚本或其他系统动作。文件步骤请放在此前"
                        );
                    }
                    if script_requests_program(action) {
                        bail!("需要运行外部程序的脚本须放在原生系统动作之前，以便预览完整命令");
                    }
                    resolve_step(step, action, inputs)?;
                    plan.rows.push(PreviewRow::success(
                        PathBuf::from(&action.name),
                        Some(PathBuf::from("执行时接收真实的上游输出")),
                    ));
                    plan.system_phase.push(SystemPhaseStep::Script(
                        step.clone(),
                        Box::new(action.clone()),
                    ));
                    plan.operation_count += 1;
                    return Ok(());
                }
                match &action.implementation {
                    ActionImplementation::DirectorySnapshot => {
                        if index != 0 {
                            bail!("目录快照必须放在第一条启用的步骤");
                        }
                        if has_work_files {
                            return Ok(());
                        }
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        let directory = substitute_references_deep(
                            "{param:directory}",
                            &resolved.parameters,
                            inputs,
                        )?;
                        let directory = Path::new(&directory);
                        if !directory.is_absolute()
                            || !directory.is_dir()
                            || is_link(&fs::symlink_metadata(directory)?)
                        {
                            bail!("请选择普通的绝对来源目录：{}", directory.display());
                        }
                        let (directory, snapshot) = collect_workspace_files(directory)
                            .with_context(|| {
                                format!("无法生成目录快照：{}", directory.display())
                            })?;
                        sources = snapshot
                            .into_iter()
                            .filter(|path| crate::domain::supported_audio_path(path))
                            .collect();
                        let file_list: Vec<Value> = sources
                            .iter()
                            .map(|p| Value::String(p.to_string_lossy().into_owned()))
                            .collect();
                        step_outputs
                            .insert(step.id.clone(), serde_json::json!({ "files": file_list }));
                        plan.snapshot = Some((directory, sources.len()));
                    }
                    ActionImplementation::ParsePlaylist => {
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        let url = substitute_references_deep(
                            "{param:url}",
                            &resolved.parameters,
                            inputs,
                        )?;
                        let limit = resolved
                            .parameters
                            .get("limit")
                            .and_then(|v| {
                                v.as_u64()
                                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                            })
                            .unwrap_or(50)
                            .clamp(1, 500) as usize;
                        let tracks = parse_playlist_items(&url, limit)
                            .with_context(|| format!("歌单解析失败：{}", url))?;
                        if tracks.is_empty() {
                            bail!("未从歌单中解析到任何曲目");
                        }
                        step_outputs
                            .insert(step.id.clone(), serde_json::json!({ "tracks": tracks }));
                        plan.playlist_tracks = tracks;
                        plan.operation_count += plan.playlist_tracks.len();
                        has_playlist_or_download = true;
                    }
                    ActionImplementation::DownloadTracks => {
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        if let Some(bound_tracks) = resolved
                            .parameters
                            .get("tracks")
                            .and_then(|v| {
                                serde_json::from_value::<Vec<PlaylistTrack>>(v.clone()).ok()
                            })
                            .filter(|items| !items.is_empty())
                        {
                            plan.playlist_tracks = bound_tracks;
                        }
                        let output_dir = substitute_references_deep(
                            "{param:output_dir}",
                            &resolved.parameters,
                            inputs,
                        )?;
                        let dir_path = PathBuf::from(&output_dir);
                        if !dir_path.is_absolute() {
                            bail!("下载目录必须是绝对路径：{}", dir_path.display());
                        }
                        plan.permissions.push(ReviewedPermission {
                            step: step_info.clone(),
                            risk: Risk::Medium,
                            detail: format!("下载目录 · {}", dir_path.display()),
                        });
                        let quality = resolved
                            .parameters
                            .get("quality")
                            .and_then(Value::as_str)
                            .unwrap_or("lossless")
                            .to_owned();
                        let platform = resolved
                            .parameters
                            .get("platform")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
                            .map(str::to_ascii_lowercase);
                        let allow_downgrade = resolved
                            .parameters
                            .get("allow_downgrade")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let skip_existing = resolved
                            .parameters
                            .get("skip_existing")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let target_mb = resolved
                            .parameters
                            .get("target_size_mb")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        let size_policy = if target_mb > 0.0 {
                            let tol_mb = resolved
                                .parameters
                                .get("size_tolerance_mb")
                                .and_then(Value::as_f64)
                                .unwrap_or(10.0)
                                .max(1.0);
                            let skip_if_out = resolved
                                .parameters
                                .get("skip_if_out_of_range")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let max_probes = resolved
                                .parameters
                                .get("max_probe_downloads")
                                .and_then(Value::as_u64)
                                .unwrap_or(2)
                                .clamp(0, 5) as usize;
                            Some(crate::domain::SizeSelectionPolicy {
                                target_bytes: (target_mb * 1024.0 * 1024.0) as u64,
                                tolerance_bytes: (tol_mb * 1024.0 * 1024.0) as u64,
                                skip_if_out_of_range: skip_if_out,
                                max_probe_downloads: max_probes,
                                allow_effects: false,
                            })
                        } else {
                            None
                        };
                        if plan.playlist_tracks.is_empty() && sources.is_empty() {
                            bail!("批量下载需要上游「歌单链接解析」提供曲目");
                        }
                        let naming = crate::settings::load_settings();
                        let predicted: Vec<Value> = plan
                            .playlist_tracks
                            .iter()
                            .map(|track| {
                                Value::String(
                                    track
                                        .preview_path(
                                            &dir_path,
                                            &quality,
                                            platform.as_deref(),
                                            &naming,
                                        )
                                        .to_string_lossy()
                                        .into_owned(),
                                )
                            })
                            .collect();
                        step_outputs
                            .insert(step.id.clone(), serde_json::json!({ "files": predicted }));
                        plan.download_stage = Some(PlannedDownloadStage {
                            step: step_info.clone(),
                            output_dir: dir_path,
                            quality,
                            platform,
                            allow_downgrade,
                            skip_existing,
                            size_policy,
                            parallelism: step.parallelism,
                        });
                        plan.operation_count += plan.playlist_tracks.len().max(1);
                        has_playlist_or_download = true;
                    }
                    ActionImplementation::Script { .. }
                        if sources.is_empty()
                            && plan.snapshot.is_none()
                            && flow.work_file_policy() != WorkFilePolicy::Required
                            && !matches!(
                                action.target,
                                super::ActionTarget::AudioFile | super::ActionTarget::MusicLibrary
                            ) =>
                    {
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        let item = serde_json::json!({
                            "inputs": inputs,
                            "step_id": step.id,
                            "upstream": step_outputs,
                        });
                        let response = super::run_action_batch(
                            action,
                            vec![item],
                            Value::Object(resolved.parameters.clone()),
                            None,
                        )
                        .with_context(|| format!("流程脚本步骤「{}」预览失败", action.name))?;
                        plan.record_script_effects(&step_info, response.effects);
                        let result_val = response.values.into_iter().next().unwrap_or(Value::Null);
                        if let Some(tracks_val) = result_val.get("tracks")
                            && let Ok(parsed) =
                                serde_json::from_value::<Vec<PlaylistTrack>>(tracks_val.clone())
                            && !parsed.is_empty()
                        {
                            plan.playlist_tracks = parsed;
                            has_playlist_or_download = true;
                        }
                        if let Some(files_val) = result_val.get("files").and_then(Value::as_array) {
                            for entry in files_val {
                                if let Some(p) = entry.as_str() {
                                    let pb = PathBuf::from(p);
                                    if pb.is_file() && crate::domain::supported_audio_path(&pb) {
                                        sources.push(pb);
                                    }
                                }
                            }
                        }
                        step_outputs.insert(step.id.clone(), result_val.clone());
                        let summary = result_val
                            .get("message")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| "脚本已就绪，点击执行运行完整动作".into());
                        plan.rows.push(PreviewRow::success(
                            PathBuf::from(&action.name),
                            Some(PathBuf::from(summary)),
                        ));
                        plan.pipeline_scripts.push((
                            step.clone(),
                            action.clone(),
                            step_outputs.get(&step.id).cloned().unwrap_or(Value::Null),
                        ));
                        plan.operation_count += 1;
                    }
                    ActionImplementation::Unsupported => {
                        bail!("动作「{}」未接入执行器（{}）", action.name, action.id);
                    }
                    _ => {
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        object_steps.push((resolved, action));
                    }
                }
                Ok(())
            })()
            .context(step_info)?;
        }
        if plan.snapshot.is_none()
            && object_steps.is_empty()
            && plan.pipeline_scripts.is_empty()
            && plan.system_phase.is_empty()
            && !has_playlist_or_download
            && !flow.has_directory_snapshot()
        {
            bail!("流程没有启用的步骤");
        }
        if plan.download_stage.is_some() {
            if let Some((step, action)) = object_steps
                .iter()
                .find(|(_, action)| script_requests_program(action))
            {
                return Err(anyhow::anyhow!(
                    "下载结果在预检时尚不可用，请分开运行下载与外部程序步骤"
                )
                .context(RunStep::new(step, action)));
            }
            plan.downstream_steps = object_steps
                .iter()
                .map(|(step, action)| (step.clone(), (*action).clone()))
                .collect();
            for track in &plan.playlist_tracks {
                let target_dir = plan.download_stage.as_ref().map(|stage| {
                    stage
                        .output_dir
                        .join(format!("{} - {}.mp3", track.artist, track.title))
                });
                plan.rows.push(PreviewRow::success(
                    PathBuf::from(format!("{} - {}", track.artist, track.title)),
                    target_dir,
                ));
            }
            return Ok(plan);
        }
        if !object_steps.is_empty() && sources.is_empty() && plan.snapshot.is_none() {
            if !plan.playlist_tracks.is_empty() {
                for track in &plan.playlist_tracks {
                    plan.rows.push(PreviewRow::success(
                        PathBuf::from(format!("{} - {}", track.artist, track.title)),
                        None,
                    ));
                }
                return Ok(plan);
            }
            if !plan.pipeline_scripts.is_empty() {
                return Ok(plan);
            }
            bail!("文件步骤需要工作文件或目录快照提供对象");
        }
        let mut source_rows = HashSet::new();
        let mut targets = HashMap::<String, usize>::new();
        plan.file_step_parallelism = object_steps
            .iter()
            .filter_map(|(step, _)| step.parallelism)
            .max();
        // Pre-read track metadata once per file (in parallel for larger batches) so script
        // batch preview and prepare_file never parse audio headers repeatedly.
        let metadata_cache: HashMap<PathBuf, (crate::library::TrackMetadata, u64, u64)> =
            if object_steps.is_empty() || sources.is_empty() {
                HashMap::new()
            } else if sources.len() <= 8 {
                sources
                    .iter()
                    .map(|p| (p.clone(), track_context(p)))
                    .collect()
            } else {
                let workers = flow.parallelism.clamp(2, 8).min(sources.len());
                let next_idx = AtomicUsize::new(0);
                let out = Mutex::new(HashMap::with_capacity(sources.len()));
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        scope.spawn(|| {
                            loop {
                                let i = next_idx.fetch_add(1, Ordering::Relaxed);
                                let Some(path) = sources.get(i) else {
                                    break;
                                };
                                let ctx = track_context(path);
                                out.lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .insert(path.clone(), ctx);
                            }
                        });
                    }
                });
                out.into_inner().unwrap_or_default()
            };
        // Pre-compute Script steps in batch using a single resident QuickJS worker per step
        let mut script_batches: HashMap<usize, Vec<Value>> = HashMap::new();
        for (step_idx, (step, action)) in object_steps.iter().enumerate() {
            if matches!(action.implementation, ActionImplementation::Script { .. }) {
                let items = sources
                    .iter()
                    .map(|path| {
                        let (metadata, duration_seconds, size_bytes) = metadata_cache
                            .get(path)
                            .cloned()
                            .unwrap_or_else(|| track_context(path));
                        serde_json::json!({
                            "path": path.to_string_lossy(),
                            "file_name": path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                            "stem": path.file_stem().map(|n| n.to_string_lossy()).unwrap_or_default(),
                            "extension": path.extension().map(|n| n.to_string_lossy()).unwrap_or_default(),
                            "title": metadata.title,
                            "artist": metadata.artist,
                            "album": metadata.album,
                            "duration_seconds": duration_seconds,
                            "size_bytes": size_bytes,
                            "inputs": inputs,
                        })
                    })
                    .collect::<Vec<_>>();
                let response = super::run_action_batch(
                    action,
                    items,
                    Value::Object(step.parameters.clone()),
                    None,
                )
                .context("批量脚本预检失败")
                .with_context(|| RunStep::new(step, action))?;
                plan.record_script_effects(&RunStep::new(step, action), response.effects);
                script_batches.insert(step_idx, response.values);
            }
        }
        for (src_idx, source) in sources.into_iter().enumerate() {
            let file = match Self::prepare_file(
                &source,
                src_idx,
                &object_steps,
                &script_batches,
                &metadata_cache,
                inputs,
                &mut source_rows,
            ) {
                Ok(Some(file)) => file,
                Ok(None) => continue,
                Err(error) => {
                    plan.rows.push(PreviewRow::from_error(source, error));
                    continue;
                }
            };
            if file.filtered_out {
                plan.files_ignored += 1;
                plan.rows.push(PreviewRow::success(source, None));
                continue;
            }
            let index = plan.rows.len();
            plan.rows
                .push(PreviewRow::success(source, Some(file.target.clone())));
            plan.resources.reads.insert(file.source_anchor.key.clone());
            let mut current_key = &file.source_anchor.key;
            for operation in &file.operations {
                if let Some(directory) = operation.target.parent() {
                    let permission = ReviewedPermission {
                        step: operation.step.clone(),
                        risk: Risk::Medium,
                        detail: format!("目标目录 · {}", directory.display()),
                    };
                    if !plan.permissions.contains(&permission) {
                        plan.permissions.push(permission);
                    }
                }
                let key = &operation.anchor.key;
                if operation.move_source {
                    plan.resources.writes.insert(current_key.clone());
                }
                plan.resources.writes.insert(key.clone());
                if let Some(previous) = targets.get(key) {
                    for row_index in [*previous, index] {
                        let row = &mut plan.rows[row_index];
                        let error = anyhow::anyhow!(
                            "批次中有多个操作目标相同：{}",
                            operation.target.display()
                        )
                        .context(operation.step.clone());
                        row.add_error(&row.source.clone(), error);
                    }
                } else {
                    targets.insert(key.clone(), index);
                }
                if let Err(error) = check_target_absent(&operation.target) {
                    let row = &mut plan.rows[index];
                    row.add_error(&row.source.clone(), error.context(operation.step.clone()));
                }
                current_key = key;
            }
            plan.operation_count += file.operations.len() + file.auto_matches.len();
            plan.files.push(file);
        }
        Ok(plan)
    }

    fn prepare_file(
        source: &Path,
        source_index: usize,
        steps: &[(WorkflowStep, &CustomAction)],
        script_batches: &HashMap<usize, Vec<Value>>,
        metadata_cache: &HashMap<PathBuf, (crate::library::TrackMetadata, u64, u64)>,
        inputs: &Map<String, Value>,
        source_rows: &mut HashSet<String>,
    ) -> Result<Option<PlannedFile>> {
        let source_anchor = PathAnchor::read(source)?;
        if !source_rows.insert(source_anchor.key.clone()) {
            return Ok(None);
        }
        let source_stamp = FileStamp::read(source)?;
        let mut current = source.to_owned();
        let mut operations = Vec::new();
        let mut auto_matches = Vec::new();
        let mut script_steps = Vec::new();
        let mut filtered_out = false;
        let mut reviewed = Vec::with_capacity(steps.len());
        if !steps.is_empty() {
            let (metadata, duration_seconds, size_bytes) = metadata_cache
                .get(source)
                .cloned()
                .unwrap_or_else(|| track_context(source));
            for (step_idx, (step, action)) in steps.iter().enumerate() {
                match &action.implementation {
                    ActionImplementation::FilterAudio => {
                        if !evaluate_filter_audio(
                            step,
                            &current,
                            &metadata,
                            duration_seconds,
                            size_bytes,
                        ) {
                            filtered_out = true;
                            reviewed.push((format!("{}（已过滤）", action.name), None));
                            break;
                        }
                        reviewed.push((action.name.clone(), None));
                    }
                    ActionImplementation::AutoMatch => {
                        let scope = step
                            .parameters
                            .get("scope")
                            .and_then(Value::as_str)
                            .unwrap_or("all")
                            .to_owned();
                        let overwrite = step
                            .parameters
                            .get("overwrite")
                            .and_then(Value::as_str)
                            .unwrap_or("blank_only")
                            .to_owned();
                        let embed_lyrics = step
                            .parameters
                            .get("embed_lyrics")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let save_lrc = step
                            .parameters
                            .get("save_lrc")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        auto_matches.push((
                            RunStep::new(step, action),
                            PlannedAutoMatch {
                                scope,
                                overwrite,
                                embed_lyrics,
                                save_lrc,
                            },
                        ));
                        reviewed.push((action.name.clone(), None));
                    }
                    ActionImplementation::Script { .. } => {
                        let (target, move_source) = if let Some(batch_val) = script_batches
                            .get(&step_idx)
                            .and_then(|vals| vals.get(source_index))
                        {
                            resolve_script_value(
                                action,
                                step,
                                inputs,
                                &current,
                                &metadata,
                                duration_seconds,
                                size_bytes,
                                batch_val,
                            )
                            .with_context(|| RunStep::new(step, action))?
                        } else {
                            run_script_instruction(
                                action,
                                step,
                                inputs,
                                &current,
                                &metadata,
                                duration_seconds,
                                size_bytes,
                            )
                            .with_context(|| RunStep::new(step, action))?
                        };
                        reviewed.push((
                            action.name.clone(),
                            (target != current).then_some(operations.len()),
                        ));
                        if target != current {
                            operations.push(PlannedOperation {
                                anchor: PathAnchor::read(&target)
                                    .with_context(|| RunStep::new(step, action))?,
                                target: target.clone(),
                                move_source,
                                step: RunStep::new(step, action),
                            });
                            current = target;
                        } else {
                            // Script did not emit a move/rename/copy instruction; preserve it so
                            // real execution runs side-effecting host APIs (tags/lyrics/fs) with dry_run = false.
                            script_steps.push(PlannedScriptStep {
                                step: RunStep::new(step, action),
                                action: (*action).clone(),
                                parameters: step.parameters.clone(),
                                flow_inputs: inputs.clone(),
                            });
                        }
                    }
                    implementation => {
                        let outcome = crate::workbench_actions::run(
                            &crate::workbench_actions::StepContext {
                                current: &current,
                                step,
                                metadata: &metadata,
                                duration_seconds,
                                size_bytes,
                            },
                            implementation,
                        )
                        .with_context(|| RunStep::new(step, action))?;
                        let (target, move_source) = (outcome.target, outcome.move_source);
                        reviewed.push((
                            action.name.clone(),
                            (target != current).then_some(operations.len()),
                        ));
                        if target != current {
                            operations.push(PlannedOperation {
                                anchor: PathAnchor::read(&target)
                                    .with_context(|| RunStep::new(step, action))?,
                                target: target.clone(),
                                move_source,
                                step: RunStep::new(step, action),
                            });
                            current = target;
                        }
                    }
                }
            }
        }
        if FileStamp::read(source)? != source_stamp {
            bail!("源文件在预览期间发生变化：{}", source.display());
        }
        Ok(Some(PlannedFile {
            source: source.to_owned(),
            target: current,
            operations,
            auto_matches,
            script_steps,
            filtered_out,
            steps: reviewed,
            source_anchor,
            source_stamp,
        }))
    }

    pub(super) fn check_errors(&self) -> Result<()> {
        if self.rows.iter().any(|row| row.error.is_some()) {
            return Err(RunPreflightError(
                self.rows.iter().flat_map(PreviewRow::log_entries).collect(),
            )
            .into());
        }
        Ok(())
    }

    pub(super) fn check_paths(&self) -> Result<()> {
        for file in &self.files {
            if let Err(error) = file.check_source() {
                return Err(
                    RunPreflightError(vec![RunLogEntry::from_error(&file.source, &error)]).into(),
                );
            }
            for operation in &file.operations {
                if let Err(error) = operation.check().context(operation.step.clone()) {
                    return Err(RunPreflightError(vec![RunLogEntry::from_error(
                        &file.source,
                        &error,
                    )])
                    .into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn executable(&self) -> bool {
        self.operation_count > 0 && self.rows.iter().all(|row| row.error.is_none())
    }

    #[cfg(test)]
    pub(super) fn execute(self, flow: &Workflow) -> Result<ExecutionReport> {
        let progress = RunProgress::default();
        self.execute_with_progress(flow, &progress, None, None)
    }

    pub(super) fn execute_with_progress(
        self,
        flow: &Workflow,
        progress: &RunProgress,
        settings: Option<&crate::settings::AppSettings>,
        grant: Option<&ExecutionGrant>,
    ) -> Result<ExecutionReport> {
        self.check_execution_grant(grant)?;
        let mut report = self.execute_regular(flow, progress, settings)?;
        progress.completed.store(0, Ordering::Relaxed);
        progress
            .total
            .store(self.system_phase.len(), Ordering::Relaxed);
        for (index, step) in self.system_phase.iter().enumerate() {
            if progress.is_cancelled() || report.failed != 0 {
                report.skipped += self.system_phase.len() - index;
                break;
            }
            progress.set_stage("正在执行已授权的系统与后续步骤…");
            match step {
                SystemPhaseStep::Native(info, action) => {
                    let mut row = PreviewRow::success(PathBuf::from(&info.name), None);
                    match action.execute(progress).context(info.clone()) {
                        Ok(output) => {
                            let detail = format!(
                                "{}\n退出码 {}\n标准输出\n{}\n标准错误\n{}",
                                output.message, output.exit_code, output.stdout, output.stderr
                            );
                            if output.exit_code == 0 {
                                row.log
                                    .push(RunLogEntry::for_step(info, action.path(), detail));
                            } else {
                                row.add_error(
                                    action.path(),
                                    anyhow::anyhow!("{detail}").context(info.clone()),
                                );
                            }
                            report.outputs.insert(info.id.clone(), serde_json::json!({"exit_code":output.exit_code,"stdout":output.stdout,"stderr":output.stderr}));
                        }
                        Err(error) => row.add_error(action.path(), error),
                    }
                    report.succeeded += usize::from(row.error.is_none());
                    report.failed += usize::from(row.error.is_some());
                    report.rows.push(row);
                }
                SystemPhaseStep::Script(step, action) => {
                    self.execute_pipeline_script(step, action, &mut report, progress);
                }
            }
            progress.completed.store(index + 1, Ordering::Relaxed);
        }
        Ok(report)
    }

    fn execute_regular(
        &self,
        flow: &Workflow,
        progress: &RunProgress,
        settings: Option<&crate::settings::AppSettings>,
    ) -> Result<ExecutionReport> {
        self.check_errors()?;
        if self.operation_count == 0 {
            bail!("没有可执行的操作");
        }
        progress.completed.store(0, Ordering::Relaxed);
        progress.total.store(0, Ordering::Relaxed);
        if progress.is_cancelled() {
            bail!("任务已取消");
        }
        if let Some(download_stage) = &self.download_stage {
            let concurrency = download_stage
                .parallelism
                .unwrap_or(flow.parallelism)
                .clamp(1, 32);
            progress.set_stage(format!("正在并发批量下载曲目（并发 {concurrency}）…"));
            let total = self.playlist_tracks.len();
            progress.total.store(total, Ordering::Relaxed);
            let app_settings = settings.cloned().unwrap_or_default();
            let api_key = crate::settings::load_api_key()
                .context("无法读取 API Key")
                .context(download_stage.step.clone())?;
            let provider = std::sync::Arc::new(
                crate::provider::ChkszProvider::new(api_key)
                    .context(download_stage.step.clone())?,
            );
            let downloader = std::sync::Arc::new(
                crate::download::DownloadManager::new(concurrency)
                    .context(download_stage.step.clone())?,
            );
            downloader.configure(concurrency, app_settings.download_connections);
            downloader.set_naming(
                app_settings.download_filename_template.clone(),
                app_settings.download_folder_mode,
            );
            fs::create_dir_all(&download_stage.output_dir)
                .context("无法创建下载目录")
                .context(download_stage.step.clone())?;

            let outcomes = block_on_runtime(async {
                use futures_util::stream::{self, StreamExt};
                let mut indexed: Vec<(usize, crate::domain::DownloadOutcome)> =
                    stream::iter(self.playlist_tracks.iter().cloned().enumerate())
                        .map(|(idx, track)| {
                            let provider = provider.clone();
                            let downloader = downloader.clone();
                            let output_dir = download_stage.output_dir.clone();
                            let quality = download_stage.quality.clone();
                            let platform = download_stage.platform.clone();
                            let skip_existing = download_stage.skip_existing;
                            let allow_downgrade = download_stage.allow_downgrade;
                            let size_policy = download_stage.size_policy.clone();
                            async move {
                                if progress.is_cancelled() {
                                    let cancelled = crate::domain::DownloadOutcome {
                                        ok: false,
                                        status: crate::domain::DownloadStatus::Skipped,
                                        error_code: Some(
                                            crate::domain::DownloadErrorCode::Cancelled,
                                        ),
                                        error: Some("已取消".into()),
                                        path: None,
                                        platform: platform.unwrap_or_default(),
                                        provider_id: String::new(),
                                        song_id: String::new(),
                                        title: track.title,
                                        artist: track.artist,
                                        album: track.album,
                                        requested_quality: quality,
                                        actual_quality: None,
                                        downgraded: false,
                                        format: None,
                                        bitrate: None,
                                        sample_rate: None,
                                        bit_depth: None,
                                        actual_bytes: None,
                                        estimated_bytes: None,
                                        size_source: crate::domain::SizeSource::Unknown,
                                        reused: false,
                                        skipped: true,
                                        candidates_checked: Vec::new(),
                                    };
                                    return (idx, cancelled);
                                }
                                let outcome = super::download_one_track(
                                    &provider,
                                    &downloader,
                                    &track.title,
                                    &track.artist,
                                    &track.album,
                                    None,
                                    &output_dir,
                                    &quality,
                                    platform.as_deref(),
                                    skip_existing,
                                    allow_downgrade,
                                    size_policy.as_ref(),
                                    &progress.cancelled,
                                )
                                .await;
                                progress.completed.fetch_add(1, Ordering::Relaxed);
                                (idx, outcome)
                            }
                        })
                        .buffer_unordered(concurrency)
                        .collect()
                        .await;
                indexed.sort_unstable_by_key(|(idx, _)| *idx);
                Ok(indexed.into_iter().map(|(_, o)| o).collect::<Vec<_>>())
            })?;

            let mut downloaded_paths = Vec::new();
            let mut rows = Vec::with_capacity(outcomes.len());
            let mut skipped = 0usize;
            let mut succeeded = 0usize;
            for (track, outcome) in self.playlist_tracks.iter().zip(outcomes) {
                let song_label = PathBuf::from(format!("{} - {}", track.artist, track.title));
                if outcome.ok {
                    if let Some(path) = outcome.path.clone() {
                        skipped += usize::from(outcome.reused);
                        succeeded += usize::from(!outcome.reused);
                        downloaded_paths.push(path.clone());
                        let mut row = PreviewRow::success(song_label, Some(path.clone()));
                        let size_text = outcome
                            .actual_bytes
                            .map(|b| format!("{:.2} MB", b as f64 / (1024.0 * 1024.0)))
                            .unwrap_or_else(|| "大小未知".into());
                        let tier_text = match (outcome.reused, outcome.actual_quality.as_deref()) {
                            (true, _) => format!("复用已有文件（{size_text}）"),
                            (false, Some(actual)) if outcome.downgraded => format!(
                                "已降档下载 · 请求 {} → 实际 {actual}（{} · {size_text}）",
                                outcome.requested_quality,
                                outcome.format.as_deref().unwrap_or("audio")
                            ),
                            (false, Some(actual)) => format!(
                                "已下载 · 档位 {actual}（{} · {size_text}）",
                                outcome.format.as_deref().unwrap_or("audio")
                            ),
                            (false, None) => format!("已下载（{size_text}）"),
                        };
                        row.log.push(RunLogEntry::for_step(
                            &download_stage.step,
                            &path,
                            tier_text,
                        ));
                        rows.push(row);
                    }
                } else if outcome.skipped {
                    skipped += 1;
                    let mut row = PreviewRow::success(song_label, None);
                    row.log.push(RunLogEntry::for_step(
                        &download_stage.step,
                        &download_stage.output_dir,
                        outcome.error.unwrap_or_else(|| "按策略跳过".into()),
                    ));
                    rows.push(row);
                } else {
                    let mut row = PreviewRow::success(song_label, None);
                    let code = outcome
                        .error_code
                        .as_ref()
                        .map(|c| format!("{c:?}"))
                        .unwrap_or_else(|| "Unknown".into());
                    let msg = outcome.error.unwrap_or_else(|| "下载失败".into());
                    row.add_error(
                        &download_stage.output_dir,
                        anyhow::anyhow!("[{code}] {msg}").context(download_stage.step.clone()),
                    );
                    rows.push(row);
                }
            }
            let failed = rows.iter().filter(|row| row.error.is_some()).count();
            let mut report = ExecutionReport {
                succeeded,
                skipped,
                rows,
                failed,
                ..ExecutionReport::default()
            };
            if !self.downstream_steps.is_empty() && !progress.is_cancelled() {
                if downloaded_paths.is_empty() {
                    let mut skip_row = PreviewRow::success(PathBuf::from("下游步骤"), None);
                    skip_row.log.push(RunLogEntry {
                        step: self
                            .downstream_steps
                            .first()
                            .map(|(s, a)| RunStep::new(s, a)),
                        path: download_stage.output_dir.clone(),
                        message: "上游无可用文件，已跳过下游步骤".into(),
                        failed: false,
                    });
                    report.skipped += 1;
                    report.rows.push(skip_row);
                    return Ok(report);
                }
                progress.set_stage("正在并发执行下游文件处理…");
                let actions: Vec<CustomAction> = self
                    .downstream_steps
                    .iter()
                    .map(|(_, a)| a.clone())
                    .collect();
                let downstream_flow = Workflow {
                    steps: self
                        .downstream_steps
                        .iter()
                        .map(|(s, _)| s.clone())
                        .collect(),
                    work_files: Some(WorkFilePolicy::Required),
                    ..flow.clone()
                };
                let sub_plan = Self::prepare(
                    &downloaded_paths,
                    &downstream_flow,
                    &actions,
                    &self.flow_inputs,
                );
                if sub_plan.executable() {
                    let sub_report = sub_plan
                        .execute_with_progress(
                            &downstream_flow,
                            progress,
                            Some(&app_settings),
                            None,
                        )
                        .unwrap_or_else(ExecutionReport::failure);
                    report.succeeded += sub_report.succeeded;
                    report.skipped += sub_report.skipped;
                    report.failed += sub_report.failed;
                    report.rows.extend(sub_report.rows);
                } else {
                    report.rows.extend(
                        sub_plan
                            .rows
                            .into_iter()
                            .filter(|row| {
                                if row.error.is_some() {
                                    report.failed += 1;
                                    true
                                } else {
                                    false
                                }
                            })
                            .collect::<Vec<_>>(),
                    );
                }
            }
            return Ok(report);
        }
        let mut report = ExecutionReport::default();
        if !self.pipeline_scripts.is_empty() {
            progress.set_stage("正在执行脚本流程…");
            progress
                .total
                .store(self.pipeline_scripts.len(), Ordering::Relaxed);
            for (idx, (step, action, _)) in self.pipeline_scripts.iter().enumerate() {
                if progress.is_cancelled() {
                    report.skipped += self.pipeline_scripts.len() - idx;
                    break;
                }
                progress.completed.store(idx, Ordering::Relaxed);
                self.execute_pipeline_script(step, action, &mut report, progress);
                progress.completed.store(idx + 1, Ordering::Relaxed);
            }
            if self.files.is_empty() {
                return Ok(report);
            }
        }
        if self.files.is_empty() && !self.playlist_tracks.is_empty() {
            let rows = self
                .playlist_tracks
                .iter()
                .map(|track| {
                    PreviewRow::success(
                        PathBuf::from(format!("{} - {}", track.artist, track.title)),
                        None,
                    )
                })
                .collect::<Vec<_>>();
            return Ok(ExecutionReport {
                succeeded: rows.len(),
                skipped: 0,
                rows,
                failed: 0,
                ..ExecutionReport::default()
            });
        }
        self.check_paths()?;
        let effective_parallelism = self
            .file_step_parallelism
            .unwrap_or(flow.parallelism)
            .clamp(1, 64);
        progress.set_stage(format!(
            "正在并发执行文件处理（并发 {effective_parallelism}）…"
        ));
        progress.completed.store(0, Ordering::Relaxed);
        progress.total.store(self.files.len(), Ordering::Relaxed);
        let parallelism = effective_parallelism.min(self.files.len().max(1));
        let app_settings = settings.cloned().unwrap_or_default();
        let needs_match = self.files.iter().any(|f| !f.auto_matches.is_empty());
        let shared_provider = if needs_match {
            let api_key = crate::settings::load_api_key().unwrap_or_default();
            crate::provider::ChkszProvider::new(api_key)
                .ok()
                .map(std::sync::Arc::new)
        } else {
            None
        };
        let next = AtomicUsize::new(0);
        let output = Mutex::new(Vec::with_capacity(self.files.len()));
        let runtime = tokio::runtime::Handle::try_current().ok();
        std::thread::scope(|scope| {
            for _ in 0..parallelism {
                scope.spawn(|| {
                    let _runtime = runtime.as_ref().map(tokio::runtime::Handle::enter);
                    loop {
                        if progress.is_cancelled() {
                            break;
                        }
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(file) = self.files.get(index) else {
                            break;
                        };
                        let row =
                            file.execute_non_script(&app_settings, shared_provider.as_deref());
                        output
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push((index, row));
                        if file.script_steps.is_empty() {
                            progress.completed.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let mut output = output.into_inner().unwrap_or_default();
        output.sort_unstable_by_key(|(index, _)| *index);
        let mut rows: Vec<_> = output.into_iter().map(|(_, row)| row).collect();

        // Execute per-file script steps in batched chunks per step (reusing resident QuickJS
        // workers across files instead of spawning a new child process for every single file).
        let max_script_steps = self
            .files
            .iter()
            .map(|f| f.script_steps.len())
            .max()
            .unwrap_or(0);
        for script_idx in 0..max_script_steps {
            if progress.is_cancelled() {
                break;
            }
            let targets: Vec<usize> = self
                .files
                .iter()
                .enumerate()
                .filter(|(i, f)| {
                    f.script_steps.len() > script_idx
                        && rows.get(*i).is_some_and(|r| r.error.is_none())
                })
                .map(|(i, _)| i)
                .collect();
            if targets.is_empty() {
                continue;
            }
            let sample_script = &self.files[targets[0]].script_steps[script_idx];
            let chunk_workers = effective_parallelism.clamp(1, 16).min(targets.len());
            let chunk_size = targets.len().div_ceil(chunk_workers);
            let chunks: Vec<&[usize]> = targets.chunks(chunk_size).collect();
            let chunk_results =
                Mutex::new(Vec::<(usize, Result<Vec<String>, anyhow::Error>)>::new());
            let rows_ref = &rows;
            let files_ref = &self.files;
            let script_programs_ref = &self.script_programs;
            let chunk_results_ref = &chunk_results;
            std::thread::scope(|scope| {
                for chunk in chunks {
                    scope.spawn(move || {
                        if progress.is_cancelled() {
                            return;
                        }
                        let items: Vec<Value> = chunk
                            .iter()
                            .map(|&file_idx| {
                                let current = rows_ref[file_idx]
                                    .target
                                    .as_deref()
                                    .unwrap_or(&files_ref[file_idx].source);
                                let (metadata, duration_seconds, size_bytes) =
                                    track_context(current);
                                let script = &files_ref[file_idx].script_steps[script_idx];
                                serde_json::json!({
                                    "path": current.to_string_lossy(),
                                    "file_name": current.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                                    "stem": current.file_stem().map(|n| n.to_string_lossy()).unwrap_or_default(),
                                    "extension": current.extension().map(|n| n.to_string_lossy()).unwrap_or_default(),
                                    "title": metadata.title,
                                    "artist": metadata.artist,
                                    "album": metadata.album,
                                    "duration_seconds": duration_seconds,
                                    "size_bytes": size_bytes,
                                    "inputs": script.flow_inputs,
                                })
                            })
                            .collect();
                        let res = super::run_action_batch(
                            &sample_script.action,
                            items,
                            Value::Object(sample_script.parameters.clone()),
                            Some((
                                progress,
                                script_programs_ref
                                    .get(&sample_script.step.id)
                                    .cloned()
                                    .unwrap_or_default(),
                            )),
                        );
                        let mut guard = chunk_results_ref
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        match res {
                            Ok(response) => {
                                for (pos, &file_idx) in chunk.iter().enumerate() {
                                    let logs = if pos == 0 {
                                        response.logs.clone()
                                    } else {
                                        Vec::new()
                                    };
                                    guard.push((file_idx, Ok(logs)));
                                }
                            }
                            Err(err) => {
                                let msg = format!("{err:#}");
                                for &file_idx in chunk {
                                    guard.push((file_idx, Err(anyhow::anyhow!("{msg}"))));
                                }
                            }
                        }
                    });
                }
            });
            for (file_idx, res) in chunk_results.into_inner().unwrap_or_default() {
                let script = &self.files[file_idx].script_steps[script_idx];
                let current = rows[file_idx]
                    .target
                    .clone()
                    .unwrap_or_else(|| self.files[file_idx].source.clone());
                match res {
                    Ok(logs) => {
                        rows[file_idx].log.push(RunLogEntry::for_step(
                            &script.step,
                            &current,
                            "脚本执行完成".into(),
                        ));
                        rows[file_idx].log.extend(
                            logs.into_iter()
                                .map(|m| RunLogEntry::for_step(&script.step, &current, m)),
                        );
                    }
                    Err(err) => {
                        rows[file_idx].add_error(&current, err.context(script.step.clone()));
                    }
                }
                if script_idx + 1 == self.files[file_idx].script_steps.len() {
                    progress.completed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let failed = rows.iter().filter(|row| row.error.is_some()).count();
        let unchanged = rows
            .iter()
            .filter(|row| {
                row.error.is_none()
                    && row.target.as_ref() == Some(&row.source)
                    && row.log.is_empty()
            })
            .count();
        report.succeeded += rows.len() - failed - unchanged;
        report.skipped += unchanged + self.files_ignored + self.files.len() - rows.len();
        report.failed += failed;
        report.rows.extend(rows);
        Ok(report)
    }

    fn execute_pipeline_script(
        &self,
        step: &WorkflowStep,
        action: &CustomAction,
        report: &mut ExecutionReport,
        progress: &RunProgress,
    ) {
        let info = RunStep::new(step, action);
        let item = serde_json::json!({"inputs": self.flow_inputs, "step_id": step.id, "upstream": report.outputs});
        let mut row = PreviewRow::success(PathBuf::from(&action.name), None);
        match resolve_step_with_outputs(step, action, &self.flow_inputs, &report.outputs)
            .and_then(|resolved| {
                super::run_action_batch(
                    action,
                    vec![item],
                    Value::Object(resolved.parameters),
                    Some((
                        progress,
                        self.script_programs
                            .get(&step.id)
                            .cloned()
                            .unwrap_or_default(),
                    )),
                )
            })
            .context(info.clone())
        {
            Ok(response) => {
                let value = response.values.into_iter().next().unwrap_or(Value::Null);
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| "执行完成".into());
                report.outputs.insert(step.id.clone(), value);
                row.log
                    .push(RunLogEntry::for_step(&info, Path::new(""), message));
                row.log.extend(
                    response
                        .logs
                        .into_iter()
                        .map(|message| RunLogEntry::for_step(&info, Path::new(""), message)),
                );
                report.succeeded += 1;
            }
            Err(error) => {
                row.add_error(Path::new(""), error);
                report.failed += 1;
            }
        }
        report.rows.push(row);
    }
}

impl PlannedOperation {
    fn check(&self) -> Result<()> {
        self.anchor.check(&self.target)?;
        check_target_absent(&self.target)
    }
}

impl PlannedFile {
    fn check_source(&self) -> Result<()> {
        self.source_anchor.check(&self.source)?;
        if FileStamp::read(&self.source)? != self.source_stamp {
            bail!("源文件在预览后发生变化：{}", self.source.display());
        }
        Ok(())
    }

    fn execute_non_script(
        &self,
        settings: &crate::settings::AppSettings,
        shared_provider: Option<&crate::provider::ChkszProvider>,
    ) -> PreviewRow {
        let mut current = self.source.as_path();
        let mut applied = 0;
        let mut row = PreviewRow::success(self.source.clone(), None);
        let result: Result<()> = (|| {
            self.check_source()?;
            for operation in &self.operations {
                (|| -> Result<()> {
                    operation.check()?;
                    if let Some(parent) = operation.target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    operation.check()?;
                    copy_create_new(current, &operation.target)?;
                    if operation.move_source
                        && let Err(error) = fs::remove_file(current)
                    {
                        fs::remove_file(&operation.target).with_context(|| {
                            format!(
                                "无法删除源文件（{error}），也无法清理副本 {}",
                                operation.target.display()
                            )
                        })?;
                        return Err(error.into());
                    }
                    Ok(())
                })()
                .context(operation.step.clone())?;
                current = &operation.target;
                row.log.push(RunLogEntry::for_step(
                    &operation.step,
                    current,
                    "已写入目标文件".into(),
                ));
                applied += 1;
            }
            for (step, matched) in &self.auto_matches {
                let detail =
                    execute_auto_match_detailed(current, matched, settings, shared_provider)
                        .context(step.clone())?;
                row.log.push(RunLogEntry::for_step(
                    step,
                    current,
                    format_auto_match_summary(&detail),
                ));
                applied += 1;
            }
            Ok(())
        })();
        row.target = Some(current.to_owned());
        if let Err(error) = result {
            row.add_error(
                current,
                error.context(format!(
                    "已完成 {applied}/{} 步",
                    self.operations.len() + self.auto_matches.len() + self.script_steps.len()
                )),
            );
        }
        row
    }
}

fn format_match_status(status: &crate::matching::MatchItemStatus) -> &'static str {
    use crate::matching::MatchItemStatus;
    match status {
        MatchItemStatus::Written => "已写入",
        MatchItemStatus::KeptExisting => "保留已有",
        MatchItemStatus::NotFound => "未找到",
        MatchItemStatus::Disabled => "未启用",
        MatchItemStatus::Failed => "写入失败",
    }
}

fn format_auto_match_summary(report: &crate::matching::AutoMatchDetailedReport) -> String {
    let tags_part = if !report.tags_written_fields.is_empty() {
        format!(
            "标签：{}（{}）",
            format_match_status(&report.tags_status),
            report.tags_written_fields.join(",")
        )
    } else if let Some(reason) = &report.tags_reason {
        format!(
            "标签：{}（{reason}）",
            format_match_status(&report.tags_status)
        )
    } else {
        format!("标签：{}", format_match_status(&report.tags_status))
    };
    let lyrics_part = match (
        &report.lyrics_reason,
        report.lyrics_embedded,
        &report.lyrics_sidecar_path,
    ) {
        (_, true, Some(_)) => "歌词：已内嵌+已存LRC".to_owned(),
        (_, true, None) => "歌词：已内嵌".to_owned(),
        (_, false, Some(_)) => "歌词：已存LRC".to_owned(),
        (Some(reason), _, _) => format!(
            "歌词：{}（{reason}）",
            format_match_status(&report.lyrics_status)
        ),
        (None, _, _) => format!("歌词：{}", format_match_status(&report.lyrics_status)),
    };
    let cover_part = match (report.cover_bytes, &report.cover_reason) {
        (Some(bytes), _) => format!("封面：已写入（{} KiB）", bytes / 1024),
        (None, Some(reason)) => format!(
            "封面：{}（{reason}）",
            format_match_status(&report.cover_status)
        ),
        (None, None) => format!("封面：{}", format_match_status(&report.cover_status)),
    };
    format!(
        "范围 {} · {tags_part} · {lyrics_part} · {cover_part}",
        report.effective_scope
    )
}

fn evaluate_filter_audio(
    step: &WorkflowStep,
    current: &Path,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> bool {
    let field = step
        .parameters
        .get("field")
        .and_then(Value::as_str)
        .unwrap_or("artist");
    let operator = step
        .parameters
        .get("operator")
        .and_then(Value::as_str)
        .unwrap_or("contains");
    let target = step
        .parameters
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if field == "missing_tags" {
        let missing = metadata.title.trim().is_empty()
            || metadata.artist.trim().is_empty()
            || metadata.album.trim().is_empty();
        return match operator {
            "empty" => missing,
            "not_empty" => !missing,
            _ => missing,
        };
    }
    if field == "has_cover" {
        return match operator {
            "empty" => !metadata.has_cover,
            "not_empty" => metadata.has_cover,
            "equals" => metadata.has_cover == target.eq_ignore_ascii_case("true"),
            _ => metadata.has_cover,
        };
    }
    if field == "has_lyrics" {
        let has = !metadata.lyrics.trim().is_empty();
        return match operator {
            "empty" => !has,
            "not_empty" => has,
            "equals" => has == target.eq_ignore_ascii_case("true"),
            _ => has,
        };
    }
    if field == "duration_seconds" {
        let rhs: u64 = target.parse().unwrap_or(0);
        return match operator {
            "gt" => duration_seconds > rhs,
            "gte" => duration_seconds >= rhs,
            "lt" => duration_seconds < rhs,
            "lte" => duration_seconds <= rhs,
            "equals" => duration_seconds == rhs,
            _ => true,
        };
    }
    if field == "size_mb" {
        let size_mb = size_bytes as f64 / (1024.0 * 1024.0);
        let rhs: f64 = target.parse().unwrap_or(0.0);
        return match operator {
            "gt" => size_mb > rhs,
            "gte" => size_mb >= rhs,
            "lt" => size_mb < rhs,
            "lte" => size_mb <= rhs,
            "equals" => (size_mb - rhs).abs() < 0.5,
            _ => true,
        };
    }
    let ext = current
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let actual = match field {
        "artist" => metadata.artist.as_str(),
        "album" => metadata.album.as_str(),
        "title" => metadata.title.as_str(),
        "genre" => metadata.genre.as_str(),
        "year" => metadata.year.as_str(),
        "extension" => ext.as_str(),
        _ => "",
    };
    match operator {
        "contains" => actual.to_lowercase().contains(&target.to_lowercase()),
        "equals" => actual.eq_ignore_ascii_case(target),
        "not_empty" => !actual.trim().is_empty(),
        "empty" => actual.trim().is_empty(),
        _ => true,
    }
}

fn prepare_auto_match_settings(
    matched: &PlannedAutoMatch,
    settings: &crate::settings::AppSettings,
) -> crate::settings::AppSettings {
    use crate::library::MetadataField;
    let mut run_settings = settings.clone();
    run_settings.overwrite_existing_tags = matched.overwrite == "overwrite_all";
    run_settings.embed_lyrics = matched.embed_lyrics;
    run_settings.save_sidecar_lrc = matched.save_lrc;
    let lyrics_idx = MetadataField::ALL
        .iter()
        .position(|f| *f == MetadataField::Lyrics);
    let cover_idx = MetadataField::ALL
        .iter()
        .position(|f| *f == MetadataField::Cover);
    match matched.scope.as_str() {
        "tags_only" | "tags" => {
            if let Some(i) = lyrics_idx {
                run_settings.match_fields[i] = false;
            }
            if let Some(i) = cover_idx {
                run_settings.match_fields[i] = false;
            }
        }
        "lyrics_only" | "lyrics" => {
            run_settings.match_fields = [false; 22];
            if let Some(i) = lyrics_idx {
                run_settings.match_fields[i] = true;
            }
        }
        "cover_only" | "cover" => {
            run_settings.match_fields = [false; 22];
            if let Some(i) = cover_idx {
                run_settings.match_fields[i] = true;
            }
        }
        _ => {}
    }
    run_settings
}

pub(super) async fn execute_auto_match_detailed_async(
    path: &Path,
    matched: &PlannedAutoMatch,
    settings: &crate::settings::AppSettings,
    provider: &crate::provider::ChkszProvider,
) -> Result<crate::matching::AutoMatchDetailedReport> {
    let track = crate::library::read_track(path)?;
    let run_settings = prepare_auto_match_settings(matched, settings);
    crate::matching::auto_match_detailed(provider, &track, &run_settings, &matched.scope).await
}

pub(super) fn execute_auto_match_detailed(
    path: &Path,
    matched: &PlannedAutoMatch,
    settings: &crate::settings::AppSettings,
    shared_provider: Option<&crate::provider::ChkszProvider>,
) -> Result<crate::matching::AutoMatchDetailedReport> {
    let owned;
    let provider = match shared_provider {
        Some(p) => p,
        None => {
            let api_key = crate::settings::load_api_key().unwrap_or_default();
            owned = crate::provider::ChkszProvider::new(api_key)?;
            &owned
        }
    };
    block_on_runtime(execute_auto_match_detailed_async(
        path, matched, settings, provider,
    ))
}

pub(super) fn parse_playlist_items(url_or_path: &str, limit: usize) -> Result<Vec<PlaylistTrack>> {
    let trimmed = url_or_path.trim();
    if trimmed.is_empty() {
        bail!("歌单链接或路径不能为空");
    }
    let local_path = Path::new(trimmed);
    if local_path.is_file() {
        let meta = fs::metadata(local_path)?;
        if meta.len() > 4 * 1024 * 1024 {
            bail!("本地歌单文件超过 4 MiB 上限");
        }
        let content = fs::read_to_string(local_path)?;
        return Ok(parse_playlist_text(&content, limit));
    }
    let parsed_url = reqwest::Url::parse(trimmed).context("歌单链接格式无效")?;
    let host = parsed_url
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("MusicDesk/1.0")
        .build()?;
    block_on_runtime(async {
        if host == "163.com" || host.ends_with(".163.com") {
            let id = extract_query_or_digits(trimmed, "id")
                .context("无法从网易云歌单链接提取歌单 ID")?;
            let api = format!("https://music.163.com/api/v6/playlist/detail?id={id}&n={limit}");
            let body: Value = client
                .get(&api)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let tracks = body["playlist"]["tracks"]
                .as_array()
                .or_else(|| body["result"]["tracks"].as_array())
                .cloned()
                .unwrap_or_default();
            return Ok(tracks
                .into_iter()
                .take(limit)
                .filter_map(|item| {
                    let title = item["name"].as_str()?.trim().to_string();
                    let artist = item["ar"]
                        .as_array()
                        .or_else(|| item["artists"].as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|a| a["name"].as_str())
                                .collect::<Vec<_>>()
                                .join("/")
                        })
                        .unwrap_or_default();
                    let album = item["al"]["name"]
                        .as_str()
                        .or_else(|| item["album"]["name"].as_str())
                        .unwrap_or_default()
                        .to_string();
                    Some(PlaylistTrack {
                        title,
                        artist,
                        album,
                    })
                })
                .collect());
        }
        if host == "y.qq.com" || host.ends_with(".y.qq.com") {
            let id = extract_query_or_digits(trimmed, "id")
                .or_else(|| extract_query_or_digits(trimmed, "disstid"))
                .context("无法从 QQ 音乐歌单链接提取歌单 ID")?;
            let api = format!(
                "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&disstid={id}&format=json"
            );
            let body: Value = client
                .get(&api)
                .header("Referer", "https://y.qq.com/")
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let tracks = body["cdlist"][0]["songlist"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            return Ok(tracks
                .into_iter()
                .take(limit)
                .filter_map(|item| {
                    let title = item["songname"].as_str()?.trim().to_string();
                    let artist = item["singer"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|a| a["name"].as_str())
                                .collect::<Vec<_>>()
                                .join("/")
                        })
                        .unwrap_or_default();
                    let album = item["albumname"].as_str().unwrap_or_default().to_string();
                    Some(PlaylistTrack {
                        title,
                        artist,
                        album,
                    })
                })
                .collect());
        }
        let text = client
            .get(trimmed)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Ok(parse_playlist_text(&text, limit))
    })
}

pub(super) fn parse_playlist_text(text: &str, limit: usize) -> Vec<PlaylistTrack> {
    let m3u = parse_m3u_lines(text, limit);
    if !m3u.is_empty() {
        return m3u;
    }
    let mut tracks = Vec::new();
    for raw_line in text.lines() {
        let mut line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        // Strip leading numbering like "1. " / "01) " / "1、"
        if let Some(pos) = line.find(|c: char| !c.is_ascii_digit())
            && pos > 0
            && pos <= 4
        {
            let rest = &line[pos..];
            if let Some(stripped) = rest
                .strip_prefix(". ")
                .or_else(|| rest.strip_prefix("、"))
                .or_else(|| rest.strip_prefix(") "))
                .or_else(|| rest.strip_prefix("）"))
                .or_else(|| rest.strip_prefix('.'))
            {
                line = stripped.trim();
            }
        }
        if line.is_empty() {
            continue;
        }
        let (title, artist) = if let Some((lhs, rhs)) = line
            .split_once('\t')
            .or_else(|| line.split_once(" - "))
            .or_else(|| line.split_once(" — "))
            .or_else(|| line.split_once(" – "))
        {
            (lhs.trim().to_owned(), rhs.trim().to_owned())
        } else {
            (line.to_owned(), String::new())
        };
        if !title.is_empty() {
            tracks.push(PlaylistTrack {
                title,
                artist,
                album: String::new(),
            });
        }
        if tracks.len() >= limit {
            break;
        }
    }
    tracks
}

fn parse_m3u_lines(text: &str, limit: usize) -> Vec<PlaylistTrack> {
    let mut tracks = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let label = info
                .split_once(',')
                .map(|(_, rhs)| rhs)
                .unwrap_or(info)
                .trim();
            let (artist, title) = if let Some((a, t)) = label.split_once(" - ") {
                (a.trim().to_string(), t.trim().to_string())
            } else {
                (String::new(), label.to_string())
            };
            if !title.is_empty() {
                tracks.push(PlaylistTrack {
                    title,
                    artist,
                    album: String::new(),
                });
            }
            if tracks.len() >= limit {
                break;
            }
        }
    }
    tracks
}

fn extract_query_or_digits(url: &str, key: &str) -> Option<String> {
    if let Ok(parsed) = reqwest::Url::parse(url) {
        for (k, v) in parsed.query_pairs() {
            if k == key && v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty() {
                return Some(v.into_owned());
            }
        }
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.next_back())
            && last.chars().all(|c| c.is_ascii_digit())
            && !last.is_empty()
        {
            return Some(last.to_string());
        }
    }
    url.split(|c: char| !c.is_ascii_digit())
        .filter(|s| s.len() >= 5)
        .max_by_key(|s| s.len())
        .map(str::to_string)
}

fn check_target_absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => bail!("目标文件已存在：{}", path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("无法检查目标：{}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::{RunPlan, RunResources, WorkFilePolicy, Workflow, WorkflowStep};
    use crate::workbench::{
        DIRECTORY_SNAPSHOT_ACTION, builtin_action_definition, builtin_action_ids,
        evaluate_js_request, host_api, new_id,
    };
    use serde_json::{Map, Value, json};
    use std::{
        collections::HashSet,
        fs,
        path::{Path, PathBuf},
    };

    #[test]
    fn script_process_preview_requires_grant_and_changed_arguments_invalidate_it() {
        let source = "function run(ctx, item, input) { return ctx.process.run(input.program, [input.arg]); }";
        let executable = std::env::current_exe().unwrap();
        let input = json!({"program": executable, "arg": "preview-only"});
        let policy = host_api::Policy {
            capabilities: vec!["run_program".into()],
            ..Default::default()
        };
        let preview =
            evaluate_js_request(source, &[json!({})], &input, true, policy.clone()).unwrap();
        assert_eq!(preview.value.unwrap()["dryRun"], true);
        let denial = evaluate_js_request(source, &[json!({})], &input, false, policy.clone());
        assert!(
            denial
                .err()
                .unwrap()
                .to_string()
                .contains("未经权限审查授权")
        );

        let step = super::RunStep {
            id: "process".into(),
            name: "外部程序".into(),
            action_id: "test.process".into(),
            action_version: "1.0.0".into(),
        };
        let mut plan = RunPlan {
            operation_count: 1,
            ..Default::default()
        };
        plan.record_script_effects(&step, preview.effects);
        assert!(plan.grant(false).is_none());
        let grant = plan.grant(true).unwrap();
        assert!(plan.check_execution_grant(Some(&grant)).is_ok());
        assert_eq!(grant.script_programs[&step.id].len(), 1);

        let changed = json!({"program": executable, "arg": "changed"});
        let preview = evaluate_js_request(source, &[json!({})], &changed, true, policy).unwrap();
        let mut plan = RunPlan {
            operation_count: 1,
            ..Default::default()
        };
        plan.record_script_effects(&step, preview.effects);
        assert!(plan.check_execution_grant(Some(&grant)).is_err());
    }

    #[test]
    fn parse_playlist_text_handles_plain_txt_and_numbered_lines() {
        let raw = "\
# comment line
1. Pieces - Sum 41
02、Still Waiting - Sum 41
Fat Lip\tSum 41
In Too Deep
";
        let parsed = super::parse_playlist_text(raw, 50);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].title, "Pieces");
        assert_eq!(parsed[0].artist, "Sum 41");
        assert_eq!(parsed[1].title, "Still Waiting");
        assert_eq!(parsed[1].artist, "Sum 41");
        assert_eq!(parsed[2].title, "Fat Lip");
        assert_eq!(parsed[2].artist, "Sum 41");
        assert_eq!(parsed[3].title, "In Too Deep");
        assert_eq!(parsed[3].artist, "");
    }

    #[test]
    fn power_preview_requires_fresh_explicit_grant_and_never_executes() {
        let action = builtin_action_definition("musicdesk.shutdown").unwrap();
        let mut flow = Workflow {
            work_files: Some(WorkFilePolicy::None),
            steps: vec![WorkflowStep {
                parameters: Map::from_iter([
                    ("mode".into(), "reboot".into()),
                    ("delay_seconds".into(), 60.into()),
                ]),
                ..step("musicdesk.shutdown", "mode", "reboot")
            }],
            ..Default::default()
        };
        let actions = [action];
        let plan = RunPlan::prepare(&[], &flow, &actions, &Map::new());
        assert!(plan.executable());
        assert!(plan.requires_review());
        assert!(plan.high_risk());
        assert!(plan.grant(false).is_none());
        assert!(
            plan.permissions.iter().any(
                |entry| entry.risk == super::Risk::High && entry.detail.contains("shutdown /a")
            )
        );
        assert!(plan.check_execution_grant(None).is_err());
        let grant = plan.grant(true).unwrap();
        assert!(plan.check_execution_grant(Some(&grant)).is_ok());
        flow.steps[0]
            .parameters
            .insert("delay_seconds".into(), 61.into());
        let changed = RunPlan::prepare(&[], &flow, &actions, &Map::new());
        assert!(changed.check_execution_grant(Some(&grant)).is_err());
        flow.steps[0]
            .parameters
            .insert("delay_seconds".into(), 9.into());
        let invalid = RunPlan::prepare(&[], &flow, &actions, &Map::new());
        assert!(invalid.check_errors().is_err());
        assert!(invalid.grant(true).is_none());
    }

    #[test]
    fn permission_review_includes_inferred_risks_only_for_enabled_steps() {
        let flow = Workflow {
            steps: vec![
                step(DIRECTORY_SNAPSHOT_ACTION, "directory", "sample"),
                step("musicdesk.rename_file", "pattern", "sample"),
                WorkflowStep {
                    enabled: false,
                    ..step("musicdesk.shutdown", "mode", "shutdown")
                },
            ],
            ..Default::default()
        };
        let actions: Vec<_> = builtin_action_ids()
            .into_iter()
            .filter_map(builtin_action_definition)
            .collect();
        let permissions = super::declared_permissions(&flow, &actions);
        assert!(permissions.iter().any(|item| item.risk == super::Risk::Low
            && item.step.action_id == DIRECTORY_SNAPSHOT_ACTION));
        assert!(
            permissions
                .iter()
                .any(|item| item.risk == super::Risk::Medium
                    && item.step.action_id == "musicdesk.rename_file")
        );
        assert!(
            !permissions
                .iter()
                .any(|item| item.risk == super::Risk::High)
        );
    }

    #[cfg(windows)]
    #[test]
    fn external_program_is_blocked_without_confirmation_and_captures_output_after_grant() {
        let program =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
        let workflow_step = WorkflowStep {
            parameters: Map::from_iter([
                ("program".into(), serde_json::json!(program)),
                (
                    "args".into(),
                    serde_json::json!(["/d", "/c", "echo musicdesk-probe"]),
                ),
            ]),
            ..step("musicdesk.run_program", "program", "cmd.exe")
        };
        let step_id = workflow_step.id.clone();
        let flow = Workflow {
            steps: vec![workflow_step],
            work_files: Some(WorkFilePolicy::None),
            ..Default::default()
        };
        let actions = [builtin_action_definition("musicdesk.run_program").unwrap()];
        let plan = RunPlan::prepare(&[], &flow, &actions, &Map::new());
        assert!(
            plan.permissions
                .iter()
                .any(|item| item.detail.contains("musicdesk-probe"))
        );
        assert!(plan.execute(&flow).is_err());
        let plan = RunPlan::prepare(&[], &flow, &actions, &Map::new());
        let grant = plan.grant(true).unwrap();
        let report = plan
            .execute_with_progress(&flow, &super::RunProgress::default(), None, Some(&grant))
            .unwrap();
        assert_eq!(report.failed, 0, "{:?}", report.log_entries());
        assert_eq!(report.outputs[&step_id]["exit_code"], 0);
        assert_eq!(
            report.outputs[&step_id]["stdout"].as_str().unwrap().trim(),
            "musicdesk-probe"
        );
        assert_eq!(report.outputs[&step_id]["stderr"], "");
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn create() -> Self {
            let path = std::env::temp_dir().join(format!("musicdesk-run-plan-{}", new_id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, suffix: &str) -> PathBuf {
            self.0.join(suffix)
        }

        fn file(&self, suffix: &str) -> PathBuf {
            let path = self.path(suffix);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"fixture").unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn snapshot_step(directory: &Path) -> WorkflowStep {
        step(
            DIRECTORY_SNAPSHOT_ACTION,
            "directory",
            directory.to_str().unwrap(),
        )
    }

    fn step(action_id: &str, field: &str, value: &str) -> WorkflowStep {
        WorkflowStep {
            action_id: action_id.into(),
            parameters: Map::from_iter([(field.into(), Value::String(value.into()))]),
            ..WorkflowStep::default()
        }
    }

    fn plan(files: &[PathBuf], flow: &Workflow) -> RunPlan {
        let actions = builtin_action_ids()
            .into_iter()
            .filter_map(builtin_action_definition)
            .collect::<Vec<_>>();
        RunPlan::prepare(files, flow, &actions, &Map::new())
    }

    #[test]
    fn unchanged_files_and_non_audio_are_reported_as_skipped() {
        let fixture = Fixture::create();
        let unchanged = fixture.file("tracks/keep.mp3");
        let changed = fixture.file("other/song.mp3");
        let notes = fixture.file("tracks/readme.txt");
        let flow = Workflow {
            steps: vec![step("musicdesk.rename_file", "pattern", "keep.mp3")],
            ..Default::default()
        };
        let reviewed = plan(&[unchanged.clone(), changed, notes], &flow);
        assert!(reviewed.executable());
        assert_eq!(reviewed.files[0].steps[0].1, None);
        let result = reviewed.execute(&flow).unwrap();
        assert_eq!((result.succeeded, result.skipped, result.failed), (1, 2, 0));
        assert!(unchanged.exists());
        assert!(fixture.path("other/keep.mp3").exists());
    }

    #[test]
    fn optional_selection_takes_precedence_over_the_directory() {
        let fixture = Fixture::create();
        let selected = fixture.file("selection/selected.mp3");
        let folder_file = fixture.file("fixed/folder.mp3");
        let mut flow = Workflow {
            work_files: Some(WorkFilePolicy::Optional),
            steps: vec![
                snapshot_step(&fixture.path("fixed")),
                step("musicdesk.rename_file", "pattern", "{title}-out.mp3"),
            ],
            ..Workflow::default()
        };
        let selected_plan = plan(std::slice::from_ref(&selected), &flow);
        assert!(selected_plan.executable());
        assert!(selected_plan.snapshot.is_none());
        assert_eq!(selected_plan.rows.len(), 1);
        assert_eq!(selected_plan.rows[0].source, selected);

        let fallback = plan(&[], &flow);
        assert!(fallback.executable());
        assert_eq!(fallback.snapshot, Some((fixture.path("fixed"), 1)));
        assert_eq!(fallback.rows[0].source, folder_file);

        flow.steps[0] = snapshot_step(&fixture.path("does-not-exist"));
        assert!(plan(&[selected], &flow).executable());
        assert!(plan(&[], &flow).check_errors().is_err());
    }

    #[test]
    fn a_snapshot_is_frozen_and_the_next_step_receives_the_copy() {
        let fixture = Fixture::create();
        let source = fixture.file("source/nested/song.mp3");
        fixture.file("source/nested/lyrics.txt");
        let flow = Workflow {
            work_files: Some(WorkFilePolicy::None),
            steps: vec![
                snapshot_step(&fixture.path("source")),
                step(
                    "musicdesk.copy_file",
                    "destination",
                    fixture.path("copies").to_str().unwrap(),
                ),
                step("musicdesk.rename_file", "pattern", "{title}-reviewed.mp3"),
            ],
            ..Workflow::default()
        };
        let reviewed = plan(&[], &flow);
        assert!(reviewed.executable());
        assert_eq!(reviewed.operation_count, 2);
        let late = fixture.file("source/arrived-after-preview.mp3");
        let report = reviewed.execute(&flow).unwrap();
        assert_eq!(
            (report.succeeded, report.failed),
            (1, 0),
            "{:?}",
            report.rows
        );
        assert!(late.is_file());
        assert!(source.is_file());
        assert_eq!(
            fs::read(fixture.path("copies/song-reviewed.mp3")).unwrap(),
            b"fixture"
        );
        assert!(!fixture.path("copies/song.mp3").exists());
        assert!(
            !fixture
                .path("copies/arrived-after-preview-reviewed.mp3")
                .exists()
        );
    }

    #[test]
    fn a_changed_source_or_occupied_intermediate_target_blocks_all_writes() {
        let fixture = Fixture::create();
        let source = fixture.file("source/song.mp3");
        let other = fixture.file("source/other.mp3");
        let flow = Workflow {
            steps: vec![
                step(
                    "musicdesk.copy_file",
                    "destination",
                    fixture.path("copies").to_str().unwrap(),
                ),
                step("musicdesk.rename_file", "pattern", "{title}-reviewed.mp3"),
            ],
            ..Workflow::default()
        };
        let files = [source.clone(), other];
        let reviewed = plan(&files, &flow);
        assert!(reviewed.executable());
        fs::write(&source, b"changed after preview").unwrap();
        assert!(reviewed.execute(&flow).is_err());
        assert!(!fixture.path("copies").exists());

        let reviewed = plan(&files, &flow);
        assert!(reviewed.executable());
        let occupied = fixture.file("copies/song.mp3");
        assert!(reviewed.execute(&flow).is_err());
        assert_eq!(fs::read(occupied).unwrap(), b"fixture");
        assert!(!fixture.path("copies/other-reviewed.mp3").exists());
    }

    #[test]
    fn running_plans_conflict_by_path_and_access_mode() {
        let reader = RunResources {
            reads: HashSet::from(["music/song.mp3".into()]),
            ..RunResources::default()
        };
        let writer = RunResources {
            writes: reader.reads.clone(),
            ..RunResources::default()
        };
        assert!(!reader.conflicts(&reader));
        assert!(reader.conflicts(&writer));
        assert!(writer.conflicts(&reader));
        assert!(writer.conflicts(&writer));
    }

    #[test]
    fn clear_run_history_removes_existing_log_and_ignores_missing() {
        let directory = Fixture::create();
        let path = directory.path("runs.jsonl");
        super::clear_run_history_at(&path).unwrap();
        fs::write(&path, b"{\"timestamp\":3}\nmalformed line\n").unwrap();
        super::clear_run_history_at(&path).unwrap();
        assert!(!path.exists());
        assert!(super::load_run_history_at(&path, 10).unwrap().is_empty());
        super::clear_run_history_at(&path).unwrap();
    }

    #[test]
    fn run_history_entry_accepts_canonical_and_legacy_keys_and_ids_are_unique() {
        let legacy = super::RunHistoryEntry::parse(
            r#"{"at":1700000000,"flow_id":"f1","flow_name":"旧流程","succeeded":2,"failed":0}"#,
        )
        .unwrap();
        assert_eq!(legacy.timestamp, 1700000000);
        assert_eq!(legacy.workflow_id, "f1");
        assert_eq!(legacy.workflow_name, "旧流程");
        let canonical = super::RunHistoryEntry::parse(
            r#"{"timestamp":1700000001,"workflow_id":"f2","workflow_name":"新流程","succeeded":1,"failed":1}"#,
        )
        .unwrap();
        assert_eq!(canonical.timestamp, 1700000001);
        assert_eq!(canonical.workflow_id, "f2");
        assert_eq!(canonical.workflow_name, "新流程");
        let mixed = super::RunHistoryEntry::parse(
            r#"{"at":1700000002,"timestamp":1700000002,"flow_id":"f3","workflow_id":"f3","flow_name":"混合","workflow_name":"混合","errors":["目标已存在"]}"#,
        ).unwrap();
        assert_eq!(mixed.workflow_id, "f3");
        assert_eq!(mixed.entries[0].message, "目标已存在");
        let mut seen = HashSet::new();
        for _ in 0..64 {
            assert!(seen.insert(crate::workbench::new_id()));
        }
    }

    #[test]
    fn network_bridge_reuses_tokio_from_a_blocking_worker() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let task = runtime.spawn_blocking(|| {
            super::block_on_runtime(async {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                Ok("完成")
            })
        });
        assert_eq!(runtime.block_on(task).unwrap().unwrap(), "完成");
    }

    #[test]
    fn direct_preflight_failure_reports_step_and_file() {
        let fixture = Fixture::create();
        let source = fixture.file("source.mp3");
        let target = fixture.file("target.mp3");
        let rename = step("musicdesk.rename_file", "pattern", "target.mp3");
        let flow = Workflow {
            steps: vec![rename.clone()],
            ..Workflow::default()
        };
        let error = plan(std::slice::from_ref(&source), &flow)
            .check_errors()
            .unwrap_err();
        let report = super::ExecutionReport::failure(error);
        let logs = report.log_entries();
        assert_eq!(report.failed, 1);
        assert_eq!(logs[0].path, source);
        let step = logs[0].step.as_ref().unwrap();
        assert_eq!(step.id, rename.id);
        assert_eq!(step.action_id, rename.action_id);
        assert!(logs[0].message.contains("已存在"));
        assert_eq!(std::fs::read(target).unwrap(), b"fixture");
    }
}
