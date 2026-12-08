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
        Arc, Mutex,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlaylistTrack {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
    #[serde(default)]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) platform: Option<String>,
    #[serde(default, alias = "durationSeconds")]
    pub(crate) duration_seconds: Option<u64>,
    #[serde(default)]
    pub(crate) position: Option<usize>,
    #[serde(default)]
    pub(crate) playlist_title: Option<String>,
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
            "platform": platform.filter(|platform| ["netease", "qq", "kugou"].iter().any(|known| known.eq_ignore_ascii_case(platform)))
                .or(self.platform.as_deref()),
        }));
        super::preview_download_path(directory, &song, quality, settings)
    }
}

#[derive(Default)]
pub(crate) struct RunProgress {
    pub(crate) completed: AtomicUsize,
    pub(crate) total: AtomicUsize,
    pub(crate) cancelled: Arc<std::sync::atomic::AtomicBool>,
    stage: Mutex<String>,
    output_review: Option<Mutex<Option<Arc<OutputReview>>>>,
}

impl RunProgress {
    pub(super) fn interactive() -> Self {
        Self {
            output_review: Some(Mutex::new(None)),
            ..Self::default()
        }
    }

    pub(super) fn pending_output(&self) -> Option<Arc<OutputReview>> {
        self.output_review.as_ref()?.lock().ok()?.clone()
    }

    fn review_output(&self, request: OutputReview) -> Result<Value> {
        let Some(slot) = &self.output_review else {
            return Ok(request.original);
        };
        let (reply, submitted) = std::sync::mpsc::sync_channel(1);
        let request = Arc::new(OutputReview {
            reply: Mutex::new(Some(reply)),
            ..request
        });
        *slot.lock().unwrap_or_else(|error| error.into_inner()) = Some(request);
        let result = loop {
            if self.is_cancelled() {
                break Err(anyhow::anyhow!("已取消输出确认"));
            }
            match submitted.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(value) => break Ok(value),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(error) => break Err(error.into()),
            }
        };
        *slot.lock().unwrap_or_else(|error| error.into_inner()) = None;
        result
    }

    fn child(&self) -> Self {
        Self {
            cancelled: Arc::clone(&self.cancelled),
            ..Self::default()
        }
    }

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

pub(super) struct OutputReview {
    pub(super) step: RunStep,
    pub(super) original: Value,
    pub(super) select_tracks: bool,
    pub(super) excluded_tracks: HashSet<usize>,
    outputs: Vec<super::ActionOutput>,
    fixed_fields: HashSet<String>,
    reply: Mutex<Option<std::sync::mpsc::SyncSender<Value>>>,
}

impl OutputReview {
    pub(super) fn submit(&self, value: Value) -> Result<()> {
        validate_reviewed_output(&self.outputs, &value)?;
        for key in &self.fixed_fields {
            if value.get(key) != self.original.get(key) {
                bail!("输出「{key}」已用于文件或系统预检，不能在运行中修改");
            }
        }
        if self.select_tracks {
            selected_track_indices(&self.original["tracks"], &value["tracks"])?;
        }
        self.reply
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .context("该动作已经离开确认阶段")?
            .send(value)
            .context("流程已结束")?;
        Ok(())
    }
}

fn validate_reviewed_output(outputs: &[super::ActionOutput], value: &Value) -> Result<()> {
    let object = value.as_object().context("动作输出必须是 JSON 对象")?;
    super::validate_declared_action_output(outputs, object)
}

fn selected_track_indices(original: &Value, selected: &Value) -> Result<Vec<usize>> {
    let original = original.as_array().context("原始曲目列表无效")?;
    let selected = selected.as_array().context("确认后的曲目列表无效")?;
    let mut remaining = original.iter().enumerate();
    selected
        .iter()
        .map(|track| {
            remaining
                .find(|(_, item)| *item == track)
                .map(|(index, _)| index)
                .context("下载曲目只能从已预检的列表中按原顺序选择")
        })
        .collect()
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
    sidecars: Vec<(PathBuf, PathAnchor)>,
    recalculate: Option<(WorkflowStep, ActionImplementation)>,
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
    workflow_step: WorkflowStep,
}

enum PlannedFileStep {
    Operation(usize),
    Match(RunStep, PlannedAutoMatch),
    Script(Box<PlannedScriptStep>),
    Filter(WorkflowStep),
}

pub(super) struct PlannedFile {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    pub(super) operations: Vec<PlannedOperation>,
    execution: Vec<PlannedFileStep>,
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
    pub(super) filename_template: Option<String>,
    pub(super) folder_mode: Option<String>,
    pub(super) export_m3u8: bool,
    pub(super) connections: Option<usize>,
    track_output: Option<(String, String)>,
}

fn sanitize_playlist_folder_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    let safe: String = if reserved {
        format!("{trimmed}_")
    } else {
        trimmed.to_owned()
    };
    Some(safe.chars().take(80).collect())
}

impl PlannedDownloadStage {
    fn settings(&self, mut base: crate::settings::AppSettings) -> crate::settings::AppSettings {
        if let Some(template) = &self.filename_template {
            base.download_filename_template.clone_from(template);
        }
        match self.folder_mode.as_deref() {
            Some("flat") | Some("by_playlist") => {
                base.download_folder_mode = crate::settings::DownloadFolderMode::Flat;
            }
            Some("by_artist") => {
                base.download_folder_mode = crate::settings::DownloadFolderMode::ByArtist;
            }
            Some("by_artist_album") => {
                base.download_folder_mode = crate::settings::DownloadFolderMode::ByArtistAlbum;
            }
            _ => {}
        }
        if let Some(connections) = self.connections {
            base.download_connections = connections;
        }
        base
    }

    pub(super) fn effective_output_dir(&self, playlist_title: Option<&str>) -> PathBuf {
        if self.folder_mode.as_deref() == Some("by_playlist")
            && let Some(folder) = playlist_title.and_then(sanitize_playlist_folder_name)
        {
            return self.output_dir.join(folder);
        }
        self.output_dir.clone()
    }

    pub(super) fn folder_mode_label(&self) -> &'static str {
        match self.folder_mode.as_deref() {
            Some("by_playlist") => "按歌单名建子目录",
            Some("by_artist") => "按歌手分目录",
            Some("by_artist_album") => "按歌手/专辑分目录",
            Some("flat") => "平铺到保存目录",
            _ => "跟随下载设置",
        }
    }
}

#[derive(Default)]
pub(super) struct RunPlan {
    pub(super) rows: Vec<PreviewRow>,
    pub(super) files: Vec<PlannedFile>,
    pub(super) resources: RunResources,
    pub(super) snapshot: Option<(PathBuf, usize)>,
    pub(super) playlist_tracks: Vec<PlaylistTrack>,
    pub(super) excluded_tracks: HashSet<usize>,
    pub(super) existing_tracks: HashSet<usize>,
    pub(super) playlist_row_start: usize,
    pub(super) download_stage: Option<PlannedDownloadStage>,
    pub(super) downstream_steps: Vec<(WorkflowStep, CustomAction)>,
    pub(super) pipeline_scripts: Vec<(WorkflowStep, CustomAction, Value)>,
    download_followups: Vec<(WorkflowStep, CustomAction)>,
    input_outputs: HashMap<String, Value>,
    pub(super) flow_inputs: Map<String, Value>,
    pub(super) files_ignored: usize,
    pub(super) operation_count: usize,
    pub(super) permissions: Vec<ReviewedPermission>,
    pub(super) file_step_parallelism: Option<usize>,
    system_phase: Vec<SystemPhaseStep>,
    script_programs: HashMap<String, Vec<SystemAction>>,
    fixed_output_fields: HashMap<String, HashSet<String>>,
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
        let mut playlist_provided = false;
        let mut playlist_output = None;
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
                if step.review_output && !super::supports_output_review(action) {
                    bail!("只有带输出的流程级脚本支持运行后确认");
                }
                if !matches!(action.implementation, ActionImplementation::Script { .. })
                    || matches!(action.target, super::ActionTarget::AudioFile | super::ActionTarget::MusicLibrary)
                {
                    for (field, value) in &step.parameters {
                        if matches!(action.implementation, ActionImplementation::DownloadTracks) && field == "tracks" {
                            continue;
                        }
                        if let Some((source, output)) = super::draft::step_output_binding(value) {
                            plan.fixed_output_fields.entry(source.to_owned()).or_default().insert(output.to_owned());
                        }
                    }
                }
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
                        let output = serde_json::json!({ "files": file_list });
                        step_outputs.insert(step.id.clone(), output.clone());
                        plan.input_outputs.insert(step.id.clone(), output);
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
                            .clamp(1, 1000) as usize;
                        let tracks = parse_playlist_items(&url, limit)
                            .with_context(|| format!("歌单解析失败：{}", url))?;
                        if tracks.is_empty() {
                            bail!("未从歌单中解析到任何曲目");
                        }
                        let output = serde_json::json!({ "tracks": tracks });
                        step_outputs.insert(step.id.clone(), output.clone());
                        plan.input_outputs.insert(step.id.clone(), output);
                        plan.playlist_tracks = tracks;
                        playlist_output = Some((step.id.clone(), "tracks".into()));
                        playlist_provided = true;
                        plan.operation_count += plan.playlist_tracks.len();
                        has_playlist_or_download = true;
                    }
                    ActionImplementation::DownloadTracks => {
                        if plan.download_stage.is_some() {
                            bail!("同一流程只支持一个批量下载步骤");
                        }
                        let resolved =
                            resolve_step_with_outputs(step, action, inputs, &step_outputs)?;
                        if step
                            .parameters
                            .get("tracks")
                            .and_then(super::draft::step_output_binding)
                            .is_some()
                            && !resolved.parameters.contains_key("tracks")
                        {
                            bail!("上游没有返回已绑定的曲目列表");
                        }
                        if let Some(tracks) = resolved
                            .parameters
                            .get("tracks")
                            .filter(|value| !value.is_null())
                        {
                            plan.playlist_tracks = serde_json::from_value(tracks.clone())
                                .context("下载曲目列表格式无效")?;
                            playlist_provided = true;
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
                            .map(str::to_owned);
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
                        if !playlist_provided {
                            bail!("批量下载需要上游「歌单链接解析」提供曲目");
                        }
                        let folder_mode = resolved
                            .parameters
                            .get("folder_mode")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("inherit"))
                            .map(str::to_owned);
                        let export_m3u8 = resolved
                            .parameters
                            .get("export_m3u8")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let stage = PlannedDownloadStage {
                            step: step_info.clone(),
                            output_dir: dir_path,
                            quality,
                            platform,
                            allow_downgrade,
                            skip_existing,
                            size_policy,
                            parallelism: step.parallelism,
                            filename_template: super::nonempty_string(
                                resolved.parameters.get("filename_template"),
                            ),
                            folder_mode,
                            export_m3u8,
                            connections: super::parse_download_connections(
                                resolved.parameters.get("connections"),
                            )?,
                            track_output: step.parameters.get("tracks")
                                .and_then(super::draft::step_output_binding)
                                .map(|(source, output)| (source.to_owned(), output.to_owned()))
                                .or_else(|| (!resolved.parameters.contains_key("tracks")).then(|| playlist_output.clone()).flatten()),
                        };
                        let playlist_title = plan
                            .playlist_tracks
                            .iter()
                            .find_map(|track| track.playlist_title.as_deref());
                        let effective_dir = stage.effective_output_dir(playlist_title);
                        let naming = stage.settings(crate::settings::load_settings());
                        let predicted: Vec<Value> = plan
                            .playlist_tracks
                            .iter()
                            .map(|track| {
                                Value::String(
                                    track
                                        .preview_path(
                                            &effective_dir,
                                            &stage.quality,
                                            stage.platform.as_deref(),
                                            &naming,
                                        )
                                        .to_string_lossy()
                                        .into_owned(),
                                )
                            })
                            .collect();
                        step_outputs
                            .insert(step.id.clone(), serde_json::json!({ "files": predicted }));
                        plan.download_stage = Some(stage);
                        plan.operation_count += plan.playlist_tracks.len().max(1);
                        has_playlist_or_download = true;
                    }
                    ActionImplementation::Script { .. }
                        if plan.download_stage.is_some()
                            && !matches!(
                                action.target,
                                super::ActionTarget::AudioFile | super::ActionTarget::MusicLibrary
                            ) =>
                    {
                        if script_requests_program(action) {
                            bail!("下载结果在预检时尚不可用，请分开运行下载与脚本外部程序步骤");
                        }
                        resolve_step(step, action, inputs)?;
                        plan.download_followups.push((step.clone(), action.clone()));
                        plan.operation_count += 1;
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
                        if plan.download_stage.is_none()
                            && let Some(tracks_val) = result_val.get("tracks")
                        {
                            plan.playlist_tracks = serde_json::from_value(tracks_val.clone())
                                .context("脚本输出的曲目列表格式无效")?;
                            playlist_output = Some((step.id.clone(), "tracks".into()));
                            playlist_provided = true;
                            has_playlist_or_download = true;
                        }
                        if let Some(files_val) = result_val.get("files").and_then(Value::as_array) {
                            plan.fixed_output_fields.entry(step.id.clone()).or_default().insert("files".into());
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
                        if step.review_output {
                            bail!("确认输出的脚本此处继承了工作文件范围，请移到文件步骤之前或改为无需工作文件的流程");
                        }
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
        if let Some(stage) = &plan.download_stage {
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
            plan.playlist_row_start = plan.rows.len();
            let playlist_title = plan
                .playlist_tracks
                .iter()
                .find_map(|track| track.playlist_title.as_deref());
            let effective_dir = stage.effective_output_dir(playlist_title);
            let naming = stage.settings(crate::settings::load_settings());
            for (index, track) in plan.playlist_tracks.iter().enumerate() {
                let target = track.preview_path(
                    &effective_dir,
                    &stage.quality,
                    stage.platform.as_deref(),
                    &naming,
                );
                let exists_locally = target.is_file()
                    || ["flac", "mp3", "m4a", "wav", "ogg", "opus", "aac"]
                        .iter()
                        .any(|ext| target.with_extension(ext).is_file());
                if exists_locally {
                    plan.existing_tracks.insert(index);
                }
                plan.rows.push(PreviewRow::success(
                    PathBuf::from(format!("{} - {}", track.artist, track.title)),
                    Some(target),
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
                if operation.recalculate.is_some() {
                    continue;
                }
                let key = &operation.anchor.key;
                if operation.move_source {
                    plan.resources.writes.insert(current_key.clone());
                }
                plan.resources.writes.insert(key.clone());
                for (target, anchor) in std::iter::once((&operation.target, &operation.anchor))
                    .chain(
                        operation
                            .sidecars
                            .iter()
                            .map(|(target, anchor)| (target, anchor)),
                    )
                {
                    let key = &anchor.key;
                    plan.resources.writes.insert(key.clone());
                    if let Some(previous) = targets.get(key) {
                        for row_index in [*previous, index] {
                            let row = &mut plan.rows[row_index];
                            let error =
                                anyhow::anyhow!("批次中有多个操作目标相同：{}", target.display())
                                    .context(operation.step.clone());
                            row.add_error(&row.source.clone(), error);
                        }
                    } else {
                        targets.insert(key.clone(), index);
                    }
                    if let Err(error) = check_target_absent(target) {
                        let row = &mut plan.rows[index];
                        row.add_error(&row.source.clone(), error.context(operation.step.clone()));
                    }
                }
                current_key = key;
            }
            plan.operation_count += file.execution.len();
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
        let mut execution = Vec::new();
        let mut metadata_may_change = false;
        let sidecar_extensions = existing_sidecars(source)?;
        let mut path_may_change = false;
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
                        if metadata_may_change {
                            execution.push(PlannedFileStep::Filter(step.clone()));
                        } else if !evaluate_filter_audio(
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
                        execution.push(PlannedFileStep::Match(
                            RunStep::new(step, action),
                            PlannedAutoMatch {
                                scope,
                                overwrite,
                                embed_lyrics,
                                save_lrc,
                            },
                        ));
                        metadata_may_change = true;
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
                            operations.push(PlannedOperation::new(
                                target.clone(),
                                move_source,
                                RunStep::new(step, action),
                                &sidecar_extensions,
                                None,
                            )?);
                            current = target;
                        }
                        execution.push(PlannedFileStep::Script(Box::new(PlannedScriptStep {
                            step: RunStep::new(step, action),
                            action: (*action).clone(),
                            parameters: step.parameters.clone(),
                            flow_inputs: inputs.clone(),
                            workflow_step: step.clone(),
                        })));
                        metadata_may_change = true;
                        path_may_change = true;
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
                        let recalculate = path_may_change
                            || metadata_may_change
                                && step.parameters.values().any(|value| {
                                    value
                                        .as_str()
                                        .is_some_and(|template| template.contains('{'))
                                });
                        reviewed.push((
                            action.name.clone(),
                            (target != current || recalculate).then_some(operations.len()),
                        ));
                        if target != current || recalculate {
                            execution.push(PlannedFileStep::Operation(operations.len()));
                            operations.push(PlannedOperation::new(
                                target.clone(),
                                move_source,
                                RunStep::new(step, action),
                                &sidecar_extensions,
                                recalculate.then(|| (step.clone(), implementation.clone())),
                            )?);
                            path_may_change = recalculate;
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
            execution,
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
                if operation.recalculate.is_some() {
                    continue;
                }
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
        self.operation_count > 0
            && (self.download_stage.is_none()
                || self.playlist_tracks.is_empty()
                || self.excluded_tracks.len() < self.playlist_tracks.len())
            && self.rows.iter().all(|row| row.error.is_none())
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
                    self.execute_pipeline_script(step, action, &mut report, progress, None);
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
            let mut report = ExecutionReport {
                outputs: self.input_outputs.clone(),
                ..ExecutionReport::default()
            };
            for (step, action, preview) in &self.pipeline_scripts {
                self.execute_pipeline_script(
                    step,
                    action,
                    &mut report,
                    progress,
                    preview.get("tracks"),
                );
                if report.failed != 0 {
                    return Ok(report);
                }
            }
            let tracks_reviewed = progress.output_review.is_some()
                && download_stage
                    .track_output
                    .as_ref()
                    .is_some_and(|(source, field)| {
                        field == "tracks"
                            && self
                                .pipeline_scripts
                                .iter()
                                .any(|(step, _, _)| step.id == *source && step.review_output)
                            && !self
                                .fixed_output_fields
                                .get(source)
                                .is_some_and(|fields| fields.contains(field))
                    });
            let selected = if let Some((source, field)) = &download_stage.track_output {
                let actual = report
                    .outputs
                    .get(source)
                    .and_then(|value| value.get(field))
                    .context("上游没有提供下载曲目")?;
                let tracks: Vec<PlaylistTrack> =
                    serde_json::from_value(actual.clone()).context("实际下载曲目格式无效")?;
                selected_track_indices(
                    &serde_json::to_value(&self.playlist_tracks)?,
                    &serde_json::to_value(tracks)?,
                )?
            } else {
                (0..self.playlist_tracks.len()).collect()
            };
            let selected: HashSet<_> = selected
                .into_iter()
                .filter(|index| tracks_reviewed || !self.excluded_tracks.contains(index))
                .collect();
            let selected_count = selected.len();
            let excluded_count = self.playlist_tracks.len() - selected_count;
            report.skipped = excluded_count;
            if selected_count == 0 {
                report.outputs.insert(
                    download_stage.step.id.clone(),
                    serde_json::json!({"files": []}),
                );
                for (step, action) in &self.download_followups {
                    if progress.is_cancelled() || report.failed != 0 {
                        break;
                    }
                    self.execute_pipeline_script(step, action, &mut report, progress, None);
                }
                return Ok(report);
            }
            let concurrency = download_stage
                .parallelism
                .unwrap_or(flow.parallelism)
                .clamp(1, 64);
            let downstream_parallelism = self
                .downstream_steps
                .iter()
                .filter_map(|(step, _)| step.parallelism)
                .min()
                .unwrap_or(flow.parallelism)
                .clamp(1, 64);
            progress.set_stage(format!("正在下载并处理曲目（下载并发 {concurrency}）…"));
            progress.total.store(selected_count, Ordering::Relaxed);
            let app_settings = download_stage.settings(settings.cloned().unwrap_or_default());
            let api_key = crate::settings::load_api_key().unwrap_or_default();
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
            let playlist_title = self
                .playlist_tracks
                .iter()
                .find_map(|track| track.playlist_title.as_deref());
            let effective_output_dir = download_stage.effective_output_dir(playlist_title);
            fs::create_dir_all(&effective_output_dir)
                .context("无法创建下载目录")
                .context(download_stage.step.clone())?;

            let actions: Arc<Vec<_>> = Arc::new(
                self.downstream_steps
                    .iter()
                    .map(|(_, action)| action.clone())
                    .collect(),
            );
            let downstream_flow = Arc::new(Workflow {
                steps: self
                    .downstream_steps
                    .iter()
                    .map(|(step, _)| step.clone())
                    .collect(),
                work_files: Some(WorkFilePolicy::Required),
                ..flow.clone()
            });
            let inputs = Arc::new(self.flow_inputs.clone());
            let settings = Arc::new(app_settings);
            let seen = Mutex::new(HashSet::new());

            let outcomes = block_on_runtime(async {
                use futures_util::stream::{self, StreamExt};
                let mut indexed: Vec<_> =
                    stream::iter(self.playlist_tracks.iter().cloned().enumerate())
                        .filter(|(index, _)| std::future::ready(selected.contains(index)))
                        .map(|(idx, track)| {
                            let provider = provider.clone();
                            let downloader = downloader.clone();
                            let output_dir = effective_output_dir.clone();
                            let quality = download_stage.quality.clone();
                            let platform = download_stage.platform.clone();
                            let skip_existing = download_stage.skip_existing;
                            let allow_downgrade = download_stage.allow_downgrade;
                            let size_policy = download_stage.size_policy.clone();
                            let track_label = format!("{} - {}", track.artist, track.title);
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
                                progress.set_stage(format!("正在下载：{track_label}"));
                                let outcome = super::download_one_track(
                                    &provider,
                                    &downloader,
                                    &track,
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
                                (idx, outcome)
                            }
                        })
                        .buffer_unordered(concurrency)
                        .map(|(index, outcome)| {
                            let file = outcome
                                .path
                                .as_ref()
                                .filter(|_| {
                                    outcome.ok && !actions.is_empty() && !progress.is_cancelled()
                                })
                                .filter(|path| {
                                    seen.lock()
                                        .unwrap_or_else(|error| error.into_inner())
                                        .insert(path_key(path))
                                })
                                .cloned();
                            let flow = Arc::clone(&downstream_flow);
                            let actions = Arc::clone(&actions);
                            let inputs = Arc::clone(&inputs);
                            let settings = Arc::clone(&settings);
                            let provider = Arc::clone(&provider);
                            let child_progress = progress.child();
                            async move {
                                let downstream = if let Some(file) = file {
                                    let result = tokio::task::spawn_blocking(move || {
                                        let plan = Self::prepare(&[file], &flow, &actions, &inputs);
                                        plan.check_errors()?;
                                        if !plan.executable() {
                                            return Ok(ExecutionReport {
                                                skipped: 1,
                                                rows: plan.rows,
                                                ..ExecutionReport::default()
                                            });
                                        }
                                        plan.check_execution_grant(None)?;
                                        plan.check_paths()?;
                                        let rows = plan
                                            .files
                                            .iter()
                                            .map(|file| {
                                                file.execute_ordered(
                                                    &settings,
                                                    Some(&provider),
                                                    &child_progress,
                                                    &plan.script_programs,
                                                )
                                            })
                                            .collect::<Vec<_>>();
                                        let failed =
                                            rows.iter().filter(|row| row.error.is_some()).count();
                                        Ok(ExecutionReport {
                                            succeeded: rows.len() - failed,
                                            failed,
                                            rows,
                                            ..ExecutionReport::default()
                                        })
                                    })
                                    .await
                                    .context("曲目后续处理任务异常")
                                    .and_then(|report| report);
                                    Some(result.unwrap_or_else(ExecutionReport::failure))
                                } else {
                                    None
                                };
                                progress.completed.fetch_add(1, Ordering::Relaxed);
                                (index, outcome, downstream)
                            }
                        })
                        .buffer_unordered(downstream_parallelism)
                        .collect()
                        .await;
                indexed.sort_unstable_by_key(|(index, _, _)| *index);
                Ok(indexed)
            })?;

            let mut rows = Vec::with_capacity(outcomes.len());
            let mut downloaded_paths = Vec::with_capacity(outcomes.len());
            let mut m3u_entries: Vec<(&PlaylistTrack, PathBuf)> =
                Vec::with_capacity(outcomes.len());
            let mut failed_track_indices = Vec::new();
            let mut failed_tracks_text = Vec::new();
            let mut skipped = report.skipped;
            let mut succeeded = report.succeeded;
            for (index, outcome, downstream) in outcomes {
                let track = &self.playlist_tracks[index];
                let track_line = if track.artist.trim().is_empty() {
                    track.title.clone()
                } else {
                    format!("{} - {}", track.artist, track.title)
                };
                let song_label = PathBuf::from(track_line.clone());
                if outcome.ok {
                    if let Some(path) = outcome.path.clone() {
                        skipped += usize::from(outcome.reused);
                        succeeded += usize::from(!outcome.reused);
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
                        if let Some(downstream) = downstream {
                            for next in downstream.rows {
                                if next.target.is_some() {
                                    row.target = next.target;
                                }
                                if next.error.is_some() {
                                    row.error = next.error;
                                }
                                row.log.extend(next.log);
                            }
                            if row.error.is_some() {
                                succeeded -= usize::from(!outcome.reused);
                                skipped -= usize::from(outcome.reused);
                            }
                        }
                        if row.error.is_some() {
                            failed_track_indices.push(index);
                            failed_tracks_text.push(track_line);
                        } else if let Some(path) = &row.target
                            && path.is_file()
                        {
                            downloaded_paths.push(path.clone());
                            m3u_entries.push((track, path.clone()));
                        }
                        rows.push(row);
                    }
                } else if outcome.skipped {
                    skipped += 1;
                    let mut row = PreviewRow::success(song_label, None);
                    row.log.push(RunLogEntry::for_step(
                        &download_stage.step,
                        &effective_output_dir,
                        outcome.error.unwrap_or_else(|| "按策略跳过".into()),
                    ));
                    rows.push(row);
                } else {
                    failed_track_indices.push(index);
                    failed_tracks_text.push(track_line);
                    let mut row = PreviewRow::success(song_label, None);
                    let code = outcome
                        .error_code
                        .as_ref()
                        .map(|c| format!("{c:?}"))
                        .unwrap_or_else(|| "Unknown".into());
                    let msg = outcome.error.unwrap_or_else(|| "下载失败".into());
                    let platform_label = download_stage.platform.as_deref().unwrap_or("自动");
                    let tried_suffix = if outcome.candidates_checked.is_empty() {
                        String::new()
                    } else {
                        format!(" · 已尝试 {} 个候选", outcome.candidates_checked.len())
                    };
                    row.add_error(
                        &effective_output_dir,
                        anyhow::anyhow!(
                            "[{code}] 曲目「{} - {}」（音质 {} / 平台 {platform_label}{tried_suffix}）：{msg}",
                            track.artist,
                            track.title,
                            download_stage.quality,
                        )
                        .context(download_stage.step.clone()),
                    );
                    rows.push(row);
                }
            }
            if download_stage.export_m3u8 && !m3u_entries.is_empty() {
                let m3u_stem = playlist_title
                    .and_then(sanitize_playlist_folder_name)
                    .unwrap_or_else(|| "playlist".into());
                let m3u_path = effective_output_dir.join(format!("{m3u_stem}.m3u8"));
                let mut m3u_content = String::from("#EXTM3U\n");
                for (track, path) in &m3u_entries {
                    let duration = track.duration_seconds.map(|s| s as i64).unwrap_or(-1);
                    let display = if track.artist.trim().is_empty() {
                        track.title.clone()
                    } else {
                        format!("{} - {}", track.artist, track.title)
                    };
                    let rel = path
                        .strip_prefix(&effective_output_dir)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    m3u_content.push_str(&format!("#EXTINF:{duration},{display}\n{rel}\n"));
                }
                if fs::write(&m3u_path, m3u_content.as_bytes()).is_ok() {
                    let mut m3u_row = PreviewRow::success(
                        PathBuf::from(format!("歌单列表 · {m3u_stem}.m3u8")),
                        Some(m3u_path.clone()),
                    );
                    m3u_row.log.push(RunLogEntry::for_step(
                        &download_stage.step,
                        &m3u_path,
                        format!("已生成 M3U8 播放列表（共 {} 首）", m3u_entries.len()),
                    ));
                    rows.push(m3u_row);
                    report.outputs.insert(
                        "m3u8_path".into(),
                        Value::String(m3u_path.to_string_lossy().into_owned()),
                    );
                }
            }
            let failed = rows.iter().filter(|row| row.error.is_some()).count();
            report.succeeded = succeeded;
            report.skipped = skipped;
            report.failed = failed;
            report.failed_track_indices = failed_track_indices;
            report.failed_tracks_text = failed_tracks_text;
            report.output_dir = Some(effective_output_dir);
            report.outputs.insert(
                download_stage.step.id.clone(),
                serde_json::json!({"files": downloaded_paths}),
            );
            report.rows.extend(rows);
            for (step, action) in &self.download_followups {
                if progress.is_cancelled() || report.failed != 0 {
                    break;
                }
                self.execute_pipeline_script(step, action, &mut report, progress, None);
            }
            return Ok(report);
        }
        let mut report = ExecutionReport {
            outputs: self.input_outputs.clone(),
            ..ExecutionReport::default()
        };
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
                self.execute_pipeline_script(step, action, &mut report, progress, None);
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
        let needs_match = self.files.iter().any(|file| {
            file.execution
                .iter()
                .any(|step| matches!(step, PlannedFileStep::Match(..)))
        });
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
                        let row = file.execute_ordered(
                            &app_settings,
                            shared_provider.as_deref(),
                            progress,
                            &self.script_programs,
                        );
                        output
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push((index, row));
                        progress.completed.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        let mut output = output.into_inner().unwrap_or_default();
        output.sort_unstable_by_key(|(index, _)| *index);
        let rows: Vec<_> = output.into_iter().map(|(_, row)| row).collect();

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
        expected_tracks: Option<&Value>,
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
            .and_then(|mut response| {
                let original = response.values.pop().unwrap_or(Value::Null);
                if expected_tracks.is_some() && original.get("tracks") != expected_tracks {
                    bail!("实际返回的曲目与预览不同，请重新预览");
                }
                let value = if step.review_output {
                    let fixed_fields = self
                        .fixed_output_fields
                        .get(&step.id)
                        .cloned()
                        .unwrap_or_default();
                    let select_tracks = self
                        .download_stage
                        .as_ref()
                        .and_then(|stage| stage.track_output.as_ref())
                        .is_some_and(|(source, field)| {
                            source == &step.id && field == "tracks" && !fixed_fields.contains(field)
                        });
                    progress.review_output(OutputReview {
                        step: info.clone(),
                        original,
                        select_tracks,
                        excluded_tracks: if select_tracks {
                            self.excluded_tracks.clone()
                        } else {
                            HashSet::new()
                        },
                        outputs: action.outputs.clone(),
                        fixed_fields,
                        reply: Mutex::new(None),
                    })?
                } else {
                    original
                };
                Ok((response, value))
            })
            .context(info.clone())
        {
            Ok((response, value)) => {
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
    fn new(
        target: PathBuf,
        move_source: bool,
        step: RunStep,
        sidecar_extensions: &[&str],
        recalculate: Option<(WorkflowStep, ActionImplementation)>,
    ) -> Result<Self> {
        let anchor = PathAnchor::read(&target).with_context(|| step.clone())?;
        let sidecars = sidecar_extensions
            .iter()
            .map(|extension| {
                let sidecar = target.with_extension(extension);
                let anchor = PathAnchor::read(&sidecar)?;
                Ok((sidecar, anchor))
            })
            .collect::<Result<_>>()
            .with_context(|| step.clone())?;
        Ok(Self {
            target,
            move_source,
            anchor,
            step,
            sidecars,
            recalculate,
        })
    }

    fn check(&self) -> Result<()> {
        self.anchor.check(&self.target)?;
        check_target_absent(&self.target)?;
        for (target, anchor) in &self.sidecars {
            anchor.check(target)?;
            check_target_absent(target)?;
        }
        Ok(())
    }

    fn apply(&self, current: &Path) -> Result<()> {
        self.check()?;
        if let Some(parent) = self.target.parent() {
            fs::create_dir_all(parent)?;
        }
        self.check()?;
        let extensions = existing_sidecars(current)?;
        let sidecars: Vec<_> = extensions
            .iter()
            .map(|extension| {
                (
                    current.with_extension(extension),
                    self.target.with_extension(extension),
                )
            })
            .filter(|(source, target)| path_key(source) != path_key(target))
            .collect();
        for (_, target) in &sidecars {
            check_target_absent(target)?;
        }
        let mut created = Vec::with_capacity(sidecars.len() + 1);
        let result = (|| -> Result<()> {
            copy_create_new(current, &self.target)?;
            created.push(&self.target);
            for (source, target) in &sidecars {
                copy_create_new(source, target)?;
                created.push(target);
            }
            if self.move_source {
                fs::remove_file(current)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            for target in created {
                let _ = fs::remove_file(target);
            }
            return Err(error);
        }
        if self.move_source {
            for (source, _) in sidecars {
                fs::remove_file(&source).with_context(|| {
                    format!("音频和歌词已移动，无法清理原歌词：{}", source.display())
                })?;
            }
        }
        Ok(())
    }
}

fn existing_sidecars(source: &Path) -> Result<Vec<&'static str>> {
    let mut result = Vec::new();
    for extension in ["lrc", "ttml"] {
        let sidecar = source.with_extension(extension);
        match fs::symlink_metadata(&sidecar) {
            Ok(metadata) if metadata.is_file() && !is_link(&metadata) => result.push(extension),
            Ok(_) => bail!("外挂歌词不是普通文件：{}", sidecar.display()),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(result)
}

impl PlannedFile {
    fn check_source(&self) -> Result<()> {
        self.source_anchor.check(&self.source)?;
        if FileStamp::read(&self.source)? != self.source_stamp {
            bail!("源文件在预览后发生变化：{}", self.source.display());
        }
        Ok(())
    }

    fn execute_ordered(
        &self,
        settings: &crate::settings::AppSettings,
        shared_provider: Option<&crate::provider::ChkszProvider>,
        progress: &RunProgress,
        script_programs: &HashMap<String, Vec<SystemAction>>,
    ) -> PreviewRow {
        let mut current = self.source.clone();
        let mut applied = 0;
        let mut row = PreviewRow::success(self.source.clone(), None);
        let result: Result<()> = (|| {
            self.check_source()?;
            for step in &self.execution {
                if progress.is_cancelled() {
                    bail!("任务已取消");
                }
                match step {
                    PlannedFileStep::Operation(index) => {
                        let operation = &self.operations[*index];
                        let actual = operation
                            .recalculate
                            .as_ref()
                            .map(|(step, implementation)| {
                                let (metadata, duration_seconds, size_bytes) =
                                    track_context(&current);
                                let outcome = crate::workbench_actions::run(
                                    &crate::workbench_actions::StepContext {
                                        current: &current,
                                        step,
                                        metadata: &metadata,
                                        duration_seconds,
                                        size_bytes,
                                    },
                                    implementation,
                                )?;
                                PlannedOperation::new(
                                    outcome.target,
                                    outcome.move_source,
                                    operation.step.clone(),
                                    &[],
                                    None,
                                )
                            })
                            .transpose()
                            .with_context(|| operation.step.clone())?;
                        let operation = actual.as_ref().unwrap_or(operation);
                        if operation.target != current {
                            operation
                                .apply(&current)
                                .with_context(|| operation.step.clone())?;
                            current.clone_from(&operation.target);
                            row.log.push(RunLogEntry::for_step(
                                &operation.step,
                                &current,
                                "已写入目标文件".into(),
                            ));
                        }
                    }
                    PlannedFileStep::Match(step, matched) => {
                        let detail = execute_auto_match_detailed(
                            &current,
                            matched,
                            settings,
                            shared_provider,
                        )
                        .with_context(|| step.clone())?;
                        row.log.push(RunLogEntry::for_step(
                            step,
                            &current,
                            format_auto_match_summary(&detail),
                        ));
                    }
                    PlannedFileStep::Filter(step) => {
                        let (metadata, duration_seconds, size_bytes) = track_context(&current);
                        if !evaluate_filter_audio(
                            step,
                            &current,
                            &metadata,
                            duration_seconds,
                            size_bytes,
                        ) {
                            break;
                        }
                    }
                    PlannedFileStep::Script(script) => {
                        let target = script
                            .execute(&current, progress, script_programs, &mut row)
                            .with_context(|| script.step.clone())?;
                        current = target;
                    }
                }
                applied += 1;
            }
            Ok(())
        })();
        row.target = Some(current.clone());
        if let Err(error) = result {
            row.add_error(
                &current,
                error.context(format!("已完成 {applied}/{} 步", self.execution.len())),
            );
        }
        row
    }
}

impl PlannedScriptStep {
    fn execute(
        &self,
        current: &Path,
        progress: &RunProgress,
        programs: &HashMap<String, Vec<SystemAction>>,
        row: &mut PreviewRow,
    ) -> Result<PathBuf> {
        let (metadata, duration_seconds, size_bytes) = track_context(current);
        let item = serde_json::json!({
            "path": current.to_string_lossy(),
            "file_name": current.file_name().map(|name| name.to_string_lossy()).unwrap_or_default(),
            "stem": current.file_stem().map(|name| name.to_string_lossy()).unwrap_or_default(),
            "extension": current.extension().map(|name| name.to_string_lossy()).unwrap_or_default(),
            "title": metadata.title,
            "artist": metadata.artist,
            "album": metadata.album,
            "duration_seconds": duration_seconds,
            "size_bytes": size_bytes,
            "inputs": self.flow_inputs,
        });
        let response = super::run_action_batch(
            &self.action,
            vec![item],
            Value::Object(self.parameters.clone()),
            Some((
                progress,
                programs.get(&self.step.id).cloned().unwrap_or_default(),
            )),
        )?;
        let value = response.values.first().context("脚本未返回执行结果")?;
        let (mut target, move_source) = resolve_script_value(
            &self.action,
            &self.workflow_step,
            &self.flow_inputs,
            current,
            &metadata,
            duration_seconds,
            size_bytes,
            value,
        )?;
        if target != current {
            PlannedOperation::new(target.clone(), move_source, self.step.clone(), &[], None)?
                .apply(current)?;
        } else if value.get("moved").and_then(Value::as_bool) == Some(true)
            && let Some(destination) = value.get("destination").and_then(Value::as_str)
            && !current.exists()
        {
            let moved = super::validate_script_abs_path(destination)?;
            FileStamp::read(&moved).context("脚本报告的归档文件不可用")?;
            target = moved;
        }
        row.log.push(RunLogEntry::for_step(
            &self.step,
            &target,
            "脚本执行完成".into(),
        ));
        row.log.extend(
            response
                .logs
                .into_iter()
                .map(|message| RunLogEntry::for_step(&self.step, &target, message)),
        );
        Ok(target)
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

pub(super) const PLAYLIST_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn playlist_platform(url: &reqwest::Url) -> Option<&'static str> {
    let host = url.host_str()?;
    if host == "163.com"
        || host.ends_with(".163.com")
        || host == "163cn.tv"
        || host.ends_with(".163cn.tv")
    {
        Some("netease")
    } else if host == "y.qq.com" || host.ends_with(".y.qq.com") || host == "url.cn" {
        Some("qq")
    } else {
        super::playlist_parsers::extended_playlist_platform(url)
    }
}

fn playlist_url(text: &str) -> Result<reqwest::Url> {
    let begin = text
        .find("https://")
        .or_else(|| text.find("http://"))
        .context("歌单链接格式无效")?;
    let candidate = text[begin..]
        .split(|ch: char| ch.is_whitespace() || "<>《》，。；）【】\"'".contains(ch))
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', ')']);
    let url = reqwest::Url::parse(candidate).context("歌单链接格式无效")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持无凭据的 HTTP/HTTPS 歌单链接");
    }
    Ok(url)
}

fn playlist_url_id(url: &reqwest::Url) -> Option<String> {
    fn numeric(value: &str) -> bool {
        !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
    }
    if let Some(value) = url.query_pairs().find_map(|(key, value)| {
        (matches!(key.as_ref(), "id" | "disstid") && numeric(&value)).then(|| value.into_owned())
    }) {
        return Some(value);
    }
    if let Some(fragment) = url.fragment().filter(|fragment| fragment.starts_with('/'))
        && let Ok(mut fragment_url) = url.join(fragment)
    {
        fragment_url.set_fragment(None);
        return playlist_url_id(&fragment_url);
    }
    let segments = url.path_segments()?.collect::<Vec<_>>();
    segments.windows(2).find_map(|pair| {
        (matches!(pair[0], "playlist" | "playsquare") && numeric(pair[1]))
            .then(|| pair[1].to_owned())
    })
}

fn playlist_track_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .or_else(|| value.as_u64().filter(|id| *id > 0).map(|id| id.to_string()))
}

fn dedup_playlist_tracks(tracks: Vec<PlaylistTrack>) -> Vec<PlaylistTrack> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tracks.len());
    for mut track in tracks {
        let key = if let (Some(p), Some(id)) = (&track.platform, &track.id) {
            format!("id:{}:{}", p.trim().to_ascii_lowercase(), id.trim())
        } else {
            format!(
                "ta:{}\u{1f}{}",
                track.title.trim().to_lowercase(),
                track.artist.trim().to_lowercase()
            )
        };
        if seen.insert(key) {
            track.position = Some(out.len() + 1);
            out.push(track);
        }
    }
    out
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
        let mut tracks = dedup_playlist_tracks(parse_playlist_text(&content, limit));
        for track in &mut tracks {
            track.playlist_title = local_path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned());
        }
        return Ok(tracks);
    }
    // Allow users to paste multi-line song lists directly without saving a .txt file first.
    if !trimmed.contains("http://") && !trimmed.contains("https://") {
        let tracks = dedup_playlist_tracks(parse_playlist_text(trimmed, limit));
        if !tracks.is_empty() {
            return Ok(tracks);
        }
    }
    let mut parsed_url = playlist_url(trimmed)?;
    let platform = playlist_platform(&parsed_url);
    // Redirects are constrained to the playlist's source platform.
    let client = reqwest::Client::builder()
        .pool_idle_timeout(std::time::Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .connect_timeout(std::time::Duration::from_secs(15))
        .user_agent(PLAYLIST_USER_AGENT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 8
                || platform.is_some() && playlist_platform(attempt.url()) != platform
            {
                attempt.error("歌单重定向超出支持范围")
            } else {
                attempt.follow()
            }
        }))
        .build()?;
    block_on_runtime(async {
        if platform.is_some() && playlist_url_id(&parsed_url).is_none() {
            parsed_url = client
                .get(parsed_url)
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await?
                .error_for_status()?
                .url()
                .clone();
        }
        if platform == Some("netease") {
            let id = playlist_url_id(&parsed_url).context("无法从网易云歌单链接提取歌单 ID")?;
            let api = format!("https://music.163.com/api/v6/playlist/detail?id={id}&n={limit}");
            let body: Value = client
                .get(&api)
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let mut tracks = body["playlist"]["tracks"]
                .as_array()
                .or_else(|| body["result"]["tracks"].as_array())
                .cloned()
                .unwrap_or_default();
            let playlist_title = body["playlist"]["name"]
                .as_str()
                .or_else(|| body["result"]["name"].as_str());
            // Unauthenticated NetEase playlist/detail often truncates `tracks` to 10-20 songs while
            // still returning the complete `trackIds` list; hydrate remaining IDs in batches of 200.
            if let Some(track_ids) = body["playlist"]["trackIds"]
                .as_array()
                .or_else(|| body["result"]["trackIds"].as_array())
                && tracks.len() < track_ids.len().min(limit)
            {
                let mut seen_ids: HashSet<String> = tracks
                    .iter()
                    .filter_map(|item| playlist_track_id(&item["id"]))
                    .collect();
                let missing_ids: Vec<String> = track_ids
                    .iter()
                    .take(limit)
                    .filter_map(|entry| playlist_track_id(&entry["id"]))
                    .filter(|tid| seen_ids.insert(tid.clone()))
                    .collect();
                for chunk in missing_ids.chunks(200) {
                    if tracks.len() >= limit {
                        break;
                    }
                    let c_param = serde_json::to_string(
                        &chunk
                            .iter()
                            .filter_map(|tid| tid.parse::<u64>().ok())
                            .map(|id| serde_json::json!({ "id": id }))
                            .collect::<Vec<_>>(),
                    )
                    .unwrap_or_default();
                    if c_param.is_empty() || c_param == "[]" {
                        continue;
                    }
                    if let Ok(resp) = client
                        .post("https://music.163.com/api/v3/song/detail")
                        .header("Referer", "https://music.163.com/")
                        .form(&[("c", c_param.as_str())])
                        .timeout(std::time::Duration::from_secs(15))
                        .send()
                        .await
                        && let Ok(resp) = resp.error_for_status()
                        && let Ok(detail) = resp.json::<Value>().await
                        && let Some(songs) = detail["songs"].as_array()
                    {
                        tracks.extend(songs.iter().cloned());
                    }
                }
            }
            return Ok(dedup_playlist_tracks(
                tracks
                    .into_iter()
                    .take(limit)
                    .enumerate()
                    .filter_map(|(index, item)| {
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
                            id: playlist_track_id(&item["id"]),
                            platform: Some("netease".into()),
                            duration_seconds: item["dt"]
                                .as_u64()
                                .or_else(|| item["duration"].as_u64())
                                .map(|ms| ms / 1000),
                            position: Some(index + 1),
                            playlist_title: playlist_title.map(str::to_owned),
                        })
                    })
                    .collect(),
            ));
        }
        if platform == Some("qq") {
            let id = playlist_url_id(&parsed_url).context("无法从 QQ 音乐歌单链接提取歌单 ID")?;
            let api = format!(
                "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&disstid={id}&format=json"
            );
            let body: Value = client
                .get(&api)
                .header("Referer", "https://y.qq.com/")
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let tracks = body["cdlist"][0]["songlist"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let playlist_title = body["cdlist"][0]["dissname"].as_str();
            return Ok(dedup_playlist_tracks(
                tracks
                    .into_iter()
                    .take(limit)
                    .enumerate()
                    .filter_map(|(index, item)| {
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
                            id: playlist_track_id(&item["songmid"])
                                .or_else(|| playlist_track_id(&item["songid"])),
                            platform: Some("qq".into()),
                            duration_seconds: item["interval"].as_u64(),
                            position: Some(index + 1),
                            playlist_title: playlist_title.map(str::to_owned),
                        })
                    })
                    .collect(),
            ));
        }
        if let Some(tracks) =
            super::playlist_parsers::parse_extended_playlist(&parsed_url, &client, limit).await?
        {
            return Ok(dedup_playlist_tracks(tracks));
        }
        let text = client
            .get(parsed_url)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Ok(dedup_playlist_tracks(parse_playlist_text(&text, limit)))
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
                position: Some(tracks.len() + 1),
                ..PlaylistTrack::default()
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
                    duration_seconds: info
                        .split_once(',')
                        .and_then(|(duration, _)| duration.parse().ok()),
                    position: Some(tracks.len() + 1),
                    ..PlaylistTrack::default()
                });
            }
            if tracks.len() >= limit {
                break;
            }
        }
    }
    tracks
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
    fn runtime_output_waits_for_valid_confirmation_and_binds_edited_value() {
        let action = builtin_action_definition("musicdesk.parse_playlist").unwrap();
        let step = step("musicdesk.parse_playlist", "url", "unused");
        let original = json!({"tracks": [
            {"title":"One", "artist":"", "album":""},
            {"title":"Two", "artist":"", "album":""}
        ]});
        let progress = super::RunProgress::interactive();
        std::thread::scope(|threads| {
            let worker = threads.spawn(|| {
                progress.review_output(super::OutputReview {
                    step: super::RunStep::new(&step, &action),
                    original: original.clone(),
                    select_tracks: true,
                    excluded_tracks: HashSet::new(),
                    outputs: action.outputs.clone(),
                    fixed_fields: HashSet::new(),
                    reply: std::sync::Mutex::new(None),
                })
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            let request = loop {
                if let Some(request) = progress.pending_output() {
                    break request;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            };
            assert!(request.submit(json!({"tracks":"invalid"})).is_err());
            assert!(
                request
                    .submit(json!({"tracks": [original["tracks"][1], original["tracks"][0]]}))
                    .is_err()
            );
            assert!(!worker.is_finished());
            let edited = json!({"tracks":[original["tracks"][1].clone()]});
            request.submit(edited.clone()).unwrap();
            let returned = worker.join().unwrap().unwrap();
            assert_eq!(returned, edited);
            let download = builtin_action_definition("musicdesk.download_tracks").unwrap();
            let mut downstream = crate::workbench::step_from_action(&download);
            downstream
                .parameters
                .insert("output_dir".into(), json!(std::env::temp_dir()));
            downstream.parameters.insert(
                "tracks".into(),
                json!({"$from":{"step":step.id,"output":"tracks"}}),
            );
            let bound = super::resolve_step_with_outputs(
                &downstream,
                &download,
                &Map::new(),
                &[(step.id.clone(), returned)].into(),
            )
            .unwrap();
            assert_eq!(bound.parameters["tracks"], edited["tracks"]);
        });
    }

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
    fn playlist_share_text_uses_only_recognized_id_locations() {
        let short = super::playlist_url(
            "分享《歌单》https://c6.y.qq.com/base/fcgi-bin/u?__=T123456Z @QQ音乐",
        )
        .unwrap();
        assert_eq!(super::playlist_platform(&short), Some("qq"));
        assert_eq!(super::playlist_url_id(&short), None);
        let qq = super::playlist_url("https://y.qq.com/n/ryqq_v2/playlist/9814458750。").unwrap();
        assert_eq!(super::playlist_url_id(&qq).as_deref(), Some("9814458750"));
        let netease = super::playlist_url("https://music.163.com/#/playlist?id=271533").unwrap();
        assert_eq!(super::playlist_url_id(&netease).as_deref(), Some("271533"));
    }

    #[test]
    fn explicit_empty_tracks_never_download_the_earlier_playlist() {
        let fixture = Fixture::create();
        let playlist = fixture.file("songs.txt");
        fs::write(&playlist, "一首歌 - 歌手").unwrap();
        let output = fixture.path("downloads");
        let mut download = step(
            "musicdesk.download_tracks",
            "output_dir",
            output.to_str().unwrap(),
        );
        download
            .parameters
            .insert("quality".into(), "lossless".into());
        download
            .parameters
            .insert("tracks".into(), serde_json::json!([]));
        let flow = Workflow {
            work_files: Some(WorkFilePolicy::None),
            steps: vec![
                step(
                    "musicdesk.parse_playlist",
                    "url",
                    playlist.to_str().unwrap(),
                ),
                download,
            ],
            ..Workflow::default()
        };
        let reviewed = plan(&[], &flow);
        assert!(reviewed.executable(), "{:?}", reviewed.rows);
        assert!(reviewed.playlist_tracks.is_empty());
        let report = reviewed.execute(&flow).unwrap();
        assert_eq!(report.succeeded + report.failed, 0);
        assert!(!output.exists());
    }

    #[test]
    fn playlist_review_uses_step_naming_and_disables_execution_when_all_excluded() {
        let fixture = Fixture::create();
        let output = fixture.path("downloads");
        let mut download = step(
            "musicdesk.download_tracks",
            "output_dir",
            output.to_str().unwrap(),
        );
        download
            .parameters
            .insert("quality".into(), "lossless".into());
        download.parameters.insert(
            "tracks".into(),
            serde_json::json!([{"title":"曲目","artist":"歌手","album":"专辑"}]),
        );
        download
            .parameters
            .insert("filename_template".into(), "选曲-{title}.{format}".into());
        download.parameters.insert("connections".into(), 16.into());
        let flow = Workflow {
            work_files: Some(WorkFilePolicy::None),
            steps: vec![download],
            ..Workflow::default()
        };
        let mut reviewed = plan(&[], &flow);
        assert!(reviewed.executable(), "{:?}", reviewed.rows);
        assert_eq!(
            reviewed.download_stage.as_ref().unwrap().connections,
            Some(16)
        );
        let preview = reviewed.rows[reviewed.playlist_row_start]
            .target
            .as_ref()
            .unwrap();
        assert_eq!(preview.file_stem().unwrap(), "选曲-曲目");
        reviewed.excluded_tracks.insert(0);
        assert!(!reviewed.executable());
    }

    #[test]
    fn rename_moves_sidecars_and_blocks_occupied_lyric_targets() {
        let fixture = Fixture::create();
        let audio = fixture.file("old.mp3");
        let lrc = fixture.file("old.lrc");
        let ttml = fixture.file("old.ttml");
        let conflict = fixture.file("new.lrc");
        let flow = Workflow {
            steps: vec![step("musicdesk.rename_file", "pattern", "new.mp3")],
            ..Workflow::default()
        };
        let blocked = plan(std::slice::from_ref(&audio), &flow);
        assert!(!blocked.executable());
        assert!(audio.exists() && lrc.exists() && ttml.exists());
        fs::remove_file(conflict).unwrap();
        let report = plan(std::slice::from_ref(&audio), &flow)
            .execute(&flow)
            .unwrap();
        assert_eq!((report.succeeded, report.failed), (1, 0));
        assert!(!audio.exists() && !lrc.exists() && !ttml.exists());
        for leaf in ["new.mp3", "new.lrc", "new.ttml"] {
            assert_eq!(fs::read(fixture.path(leaf)).unwrap(), b"fixture");
        }
    }

    #[test]
    fn match_runs_before_rename_and_the_rename_reads_live_tags() {
        let fixture = Fixture::create();
        let audio = fixture.path("old.mp3");
        fs::write(&audio, include_bytes!("../../tests/fixtures/tone.mp3")).unwrap();
        let mut matching = step("musicdesk.auto_match", "scope", "tags_only");
        matching
            .parameters
            .insert("overwrite".into(), "blank_only".into());
        let flow = Workflow {
            steps: vec![
                matching,
                step("musicdesk.rename_file", "pattern", "{title}-done.mp3"),
            ],
            ..Workflow::default()
        };
        let reviewed = plan(std::slice::from_ref(&audio), &flow);
        assert!(reviewed.executable(), "{:?}", reviewed.rows);
        let file = &reviewed.files[0];
        crate::library::write_selected_fields(
            &audio,
            &crate::library::TrackMetadata {
                title: "更新的标题".into(),
                ..Default::default()
            },
            &[crate::library::MetadataField::Title],
        )
        .unwrap();
        let reviewed = plan(std::slice::from_ref(&audio), &flow);
        let settings = crate::settings::AppSettings {
            match_fields: [false; 22],
            ..Default::default()
        };
        let report = reviewed
            .execute_with_progress(&flow, &super::RunProgress::default(), Some(&settings), None)
            .unwrap();
        assert_eq!(report.failed, 0, "{:?}", report.log_entries());
        let entries = report.log_entries();
        assert_eq!(
            entries[0].step.as_ref().unwrap().action_id,
            "musicdesk.auto_match"
        );
        assert_eq!(
            entries[1].step.as_ref().unwrap().action_id,
            "musicdesk.rename_file"
        );
        assert_ne!(file.target, fixture.path("更新的标题-done.mp3"));
        assert!(fixture.path("更新的标题-done.mp3").is_file());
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
    fn load_run_history_reads_canonical_and_legacy_jsonl_and_skips_bad_lines() {
        let directory = Fixture::create();
        let path = directory.path("history.jsonl");
        fs::write(
            &path,
            concat!(
                "{\"timestamp\":10,\"workflow_id\":\"canonical\",\"workflow_name\":\"Canonical\"}\n",
                "\n",
                "not-json\n",
                "{\"at\":20,\"flow_id\":\"legacy\",\"flow_name\":\"Legacy\"}\n"
            ),
        )
        .unwrap();
        let entries = super::load_run_history_at(&path, 10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].workflow_id, "legacy");
        assert_eq!(entries[0].workflow_name, "Legacy");
        assert_eq!(entries[0].timestamp, 20);
        assert_eq!(entries[1].workflow_id, "canonical");
        assert_eq!(entries[1].timestamp, 10);
    }

    #[test]
    fn load_run_history_applies_limit_from_newest_to_oldest() {
        let directory = Fixture::create();
        let path = directory.path("history.jsonl");
        fs::write(
            &path,
            (1..=4)
                .map(|timestamp| {
                    format!("{{\"timestamp\":{timestamp},\"workflow_id\":\"f{timestamp}\"}}\n")
                })
                .collect::<String>(),
        )
        .unwrap();
        let entries = super::load_run_history_at(&path, 2).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].timestamp, 4);
        assert_eq!(entries[1].timestamp, 3);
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

    #[test]
    fn playlist_folder_name_sanitizes_illegal_and_reserved_windows_names() {
        assert_eq!(
            super::sanitize_playlist_folder_name("  周杰伦: 经典精选? / 2026  ").as_deref(),
            Some("周杰伦_ 经典精选_ _ 2026")
        );
        assert_eq!(
            super::sanitize_playlist_folder_name("CON").as_deref(),
            Some("CON_")
        );
        assert_eq!(super::sanitize_playlist_folder_name("   ...  "), None);
    }

    #[test]
    fn parse_playlist_items_accepts_direct_multiline_text_and_deduplicates() {
        let raw = "1. 晴天 - 周杰伦\n2. 七里香 - 周杰伦\n3. 晴天 - 周杰伦\n";
        let tracks = super::parse_playlist_items(raw, 50).unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "晴天");
        assert_eq!(tracks[0].position, Some(1));
        assert_eq!(tracks[1].title, "七里香");
        assert_eq!(tracks[1].position, Some(2));
    }
}
