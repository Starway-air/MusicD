//! Workbench folder monitoring, file-drop auto-triggering, and scheduled workflow execution.

use super::{
    ActionImplementation, CustomAction, InputKind, WorkFilePolicy, Workflow, WorkspaceFolder,
    action_block_reason, append_run_log, path_key, resolve_action,
    run_plan::{self, RunLogEntry, RunPlan, RunProgress},
};
use anyhow::Result;
use chrono::{Datelike, Local, TimeZone, Timelike};
use gpui::Context;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) const MIN_SCHEDULE_MINUTES: u32 = 1;
pub(crate) const MAX_SCHEDULE_MINUTES: u32 = 10_080;

fn default_schedule_interval_minutes() -> u32 {
    60
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct WorkflowTrigger {
    pub on_folder_change: bool,
    pub schedule_enabled: bool,
    #[serde(default = "default_schedule_interval_minutes")]
    pub schedule_interval_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_daily_time: Option<String>,
    #[serde(default)]
    pub last_triggered_at: u64,
}

impl Default for WorkflowTrigger {
    fn default() -> Self {
        Self {
            on_folder_change: false,
            schedule_enabled: false,
            schedule_interval_minutes: default_schedule_interval_minutes(),
            schedule_daily_time: None,
            last_triggered_at: 0,
        }
    }
}

impl WorkflowTrigger {
    pub(crate) fn is_active(&self) -> bool {
        self.on_folder_change || self.schedule_enabled
    }

    pub(crate) fn summary_badge(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.on_folder_change {
            parts.push("监视触发".to_owned());
        }
        if self.schedule_enabled {
            if let Some(daily) = self
                .schedule_daily_time
                .as_deref()
                .filter(|t| parse_daily_hhmm(t).is_some())
            {
                parts.push(format!("每天 {daily}"));
            } else {
                let mins = self
                    .schedule_interval_minutes
                    .clamp(MIN_SCHEDULE_MINUTES, MAX_SCHEDULE_MINUTES);
                if mins.is_multiple_of(60) {
                    parts.push(format!("每 {} 小时", mins / 60));
                } else {
                    parts.push(format!("每 {mins} 分钟"));
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct TriggerStore {
    pub triggers: BTreeMap<String, WorkflowTrigger>,
}

fn trigger_store_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("workbench-triggers.json")
}

impl TriggerStore {
    pub(crate) fn load() -> Self {
        Self::load_at(&trigger_store_path())
    }

    pub(crate) fn load_at(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self) -> Result<()> {
        self.save_at(&trigger_store_path())
    }

    pub(crate) fn save_at(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        crate::atomic_file::write_atomic(path, &bytes)?;
        Ok(())
    }

    pub(crate) fn get(&self, workflow_id: &str) -> WorkflowTrigger {
        self.triggers.get(workflow_id).cloned().unwrap_or_default()
    }

    pub(crate) fn set(&mut self, workflow_id: String, trigger: WorkflowTrigger) {
        if trigger.is_active() || trigger.last_triggered_at > 0 {
            self.triggers.insert(workflow_id, trigger);
        } else {
            self.triggers.remove(&workflow_id);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct FileFingerprint {
    bytes: u64,
    modified_nanos: u128,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TriggerLedger {
    entries: BTreeMap<String, FileFingerprint>,
}

fn trigger_ledger_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("workbench-trigger-ledger.json")
}

fn file_fingerprint(path: &Path) -> Option<FileFingerprint> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified_nanos = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(FileFingerprint {
        bytes: meta.len(),
        modified_nanos,
    })
}

fn ledger_key(workflow_id: &str, path: &Path) -> String {
    format!("{workflow_id}\0{}", path_key(path))
}

impl TriggerLedger {
    pub(crate) fn load() -> Self {
        Self::load_at(&trigger_ledger_path())
    }

    pub(crate) fn load_at(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self) -> Result<()> {
        self.save_at(&trigger_ledger_path())
    }

    pub(crate) fn save_at(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        crate::atomic_file::write_atomic(path, &bytes)?;
        Ok(())
    }

    pub(crate) fn needs_run(&self, workflow_id: &str, path: &Path) -> bool {
        let Some(current) = file_fingerprint(path) else {
            return false;
        };
        let key = ledger_key(workflow_id, path);
        self.entries.get(&key) != Some(&current)
    }

    pub(crate) fn record(&mut self, workflow_id: &str, path: &Path) {
        if let Some(fp) = file_fingerprint(path) {
            self.entries.insert(ledger_key(workflow_id, path), fp);
        }
    }
}

pub(crate) fn parse_daily_hhmm(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    let (h, m) = trimmed.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

pub(crate) fn is_schedule_due(
    trigger: &WorkflowTrigger,
    now_unix: u64,
    local_hm: (u32, u32),
    today_ordinal: (i32, u32),
    last_ordinal: Option<(i32, u32)>,
) -> bool {
    if !trigger.schedule_enabled {
        return false;
    }
    if let Some((target_h, target_m)) = trigger
        .schedule_daily_time
        .as_deref()
        .and_then(parse_daily_hhmm)
    {
        if last_ordinal == Some(today_ordinal) {
            return false;
        }
        return local_hm >= (target_h, target_m);
    }
    let interval_secs = u64::from(
        trigger
            .schedule_interval_minutes
            .clamp(MIN_SCHEDULE_MINUTES, MAX_SCHEDULE_MINUTES),
    ) * 60;
    now_unix.saturating_sub(trigger.last_triggered_at) >= interval_secs
}

pub(crate) fn check_auto_trigger_eligibility(
    flow: &Workflow,
    actions: &[CustomAction],
) -> std::result::Result<(), String> {
    if !flow.enabled {
        return Err("流程未启用".into());
    }
    let active_steps: Vec<_> = flow.steps.iter().filter(|step| step.enabled).collect();
    if active_steps.is_empty() {
        return Err("流程没有已启用的步骤".into());
    }
    for step in active_steps {
        if step.review_output {
            return Err("含「人工确认输出」步骤，不支持后台自动触发".into());
        }
        let Some(action) = resolve_action(step, actions) else {
            return Err(format!("动作「{}」未安装", step.action_id));
        };
        if let Some(reason) = action_block_reason(action) {
            return Err(reason.to_owned());
        }
        if matches!(
            action.implementation,
            ActionImplementation::RunProgram | ActionImplementation::PowerOperation
        ) {
            return Err("含高风险系统动作，须手动预检授权，不支持后台自动触发".into());
        }
    }
    for input in &flow.runtime_inputs {
        if input.required
            && input
                .default_value
                .as_deref()
                .is_none_or(|val| val.trim().is_empty())
        {
            return Err(format!("必填运行参数「{}」缺少默认值", input.label));
        }
    }
    Ok(())
}

pub(crate) fn default_flow_inputs(flow: &Workflow) -> Map<String, Value> {
    let mut map = Map::new();
    for input in &flow.runtime_inputs {
        let Some(raw) = input
            .default_value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
        else {
            continue;
        };
        let value = match input.kind {
            InputKind::Boolean => Value::Bool(matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            )),
            InputKind::Number => raw
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(raw.to_owned())),
            _ => Value::String(raw.to_owned()),
        };
        map.insert(input.id.clone(), value);
    }
    map
}

fn collect_stable_audio(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_stable_audio(&path, out);
        } else if file_type.is_file()
            && crate::domain::supported_audio_path(&path)
            && crate::watcher::stable(&path)
        {
            out.push(path);
        }
    }
}

pub(crate) fn scan_monitored_folders(folders: &[WorkspaceFolder]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for folder in folders {
        if folder.monitor && folder.path.is_dir() {
            collect_stable_audio(&folder.path, &mut files);
        }
    }
    files.sort();
    files.dedup();
    files
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn local_ordinal_for(unix_secs: u64) -> Option<(i32, u32)> {
    if unix_secs == 0 {
        return None;
    }
    let dt = Local.timestamp_opt(unix_secs as i64, 0).single()?;
    Some((dt.year(), dt.ordinal()))
}

struct BackgroundRunOutcome {
    workflow_id: String,
    workflow_name: String,
    reason: &'static str,
    triggered_at: u64,
    succeeded: usize,
    skipped: usize,
    failed: usize,
    error: Option<String>,
}

fn run_background_flow(
    flow: Workflow,
    actions: Vec<CustomAction>,
    files: Vec<PathBuf>,
    settings: crate::settings::AppSettings,
    reason: &'static str,
) -> BackgroundRunOutcome {
    let triggered_at = now_unix_secs();
    let inputs = default_flow_inputs(&flow);
    let plan = RunPlan::prepare(&files, &flow, &actions, &inputs);
    let progress = RunProgress::default();
    match plan.execute_with_progress(&flow, &progress, Some(&settings), None) {
        Ok(report) => {
            let entries: Vec<RunLogEntry> = report
                .rows
                .iter()
                .flat_map(|row| row.log.iter().cloned())
                .collect();
            let _ = append_run_log(
                &run_plan::run_log_path(),
                &flow,
                [report.succeeded, report.skipped, report.failed],
                &entries,
            );
            let mut ledger = TriggerLedger::load();
            for path in &files {
                ledger.record(&flow.id, path);
            }
            for row in &report.rows {
                ledger.record(&flow.id, &row.source);
                if let Some(target) = &row.target {
                    ledger.record(&flow.id, target);
                }
            }
            let _ = ledger.save();
            BackgroundRunOutcome {
                workflow_id: flow.id,
                workflow_name: flow.name,
                reason,
                triggered_at,
                succeeded: report.succeeded,
                skipped: report.skipped,
                failed: report.failed,
                error: None,
            }
        }
        Err(err) => BackgroundRunOutcome {
            workflow_id: flow.id,
            workflow_name: flow.name,
            reason,
            triggered_at,
            succeeded: 0,
            skipped: 0,
            failed: files.len().max(1),
            error: Some(err.to_string()),
        },
    }
}

impl crate::MusicDesk {
    pub(crate) fn workbench_toggle_folder_monitor(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut toggled = None;
        for folder in &mut self.workbench_state.folders {
            if folder.path == path {
                folder.monitor = !folder.monitor;
                toggled = Some(folder.monitor);
                break;
            }
        }
        if let Some(enabled) = toggled {
            self.workbench_persist(cx);
            self.show_toast(
                if enabled {
                    "已开启工作台目录监视"
                } else {
                    "已关闭工作台目录监视"
                },
                false,
                cx,
            );
            cx.notify();
        }
    }

    pub(crate) fn workbench_set_trigger(
        &mut self,
        event: &super::WorkbenchSetTrigger,
        cx: &mut Context<Self>,
    ) {
        let actions = self.workbench_action_revisions();
        let eligibility_error = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == event.flow_id)
            .and_then(|flow| check_auto_trigger_eligibility(flow, &actions).err());

        let enabling = match &event.action {
            super::WorkbenchTriggerAction::ToggleFolderWatch => {
                !self.workbench_triggers.get(&event.flow_id).on_folder_change
            }
            super::WorkbenchTriggerAction::ScheduleOff => false,
            super::WorkbenchTriggerAction::ScheduleInterval(_)
            | super::WorkbenchTriggerAction::ScheduleDaily(_) => true,
        };
        if enabling && let Some(reason) = eligibility_error {
            self.show_toast(&format!("当前流程暂不支持自动触发：{reason}"), true, cx);
            return;
        }

        self.workbench_update_trigger(
            &event.flow_id,
            |trigger| match &event.action {
                super::WorkbenchTriggerAction::ToggleFolderWatch => {
                    trigger.on_folder_change = !trigger.on_folder_change;
                }
                super::WorkbenchTriggerAction::ScheduleOff => {
                    trigger.schedule_enabled = false;
                    trigger.schedule_daily_time = None;
                }
                super::WorkbenchTriggerAction::ScheduleInterval(minutes) => {
                    trigger.schedule_enabled = true;
                    trigger.schedule_interval_minutes =
                        (*minutes).clamp(MIN_SCHEDULE_MINUTES, MAX_SCHEDULE_MINUTES);
                    trigger.schedule_daily_time = None;
                }
                super::WorkbenchTriggerAction::ScheduleDaily(hhmm) => {
                    if parse_daily_hhmm(hhmm).is_some() {
                        trigger.schedule_enabled = true;
                        trigger.schedule_daily_time = Some(hhmm.clone());
                    }
                }
            },
            cx,
        );
    }

    pub(crate) fn workbench_update_trigger(
        &mut self,
        workflow_id: &str,
        mutate: impl FnOnce(&mut WorkflowTrigger),
        cx: &mut Context<Self>,
    ) {
        let mut trigger = self.workbench_triggers.get(workflow_id);
        mutate(&mut trigger);
        self.workbench_triggers.set(workflow_id.to_owned(), trigger);
        let _ = self.workbench_triggers.save();
        cx.notify();
    }

    pub(crate) fn start_workbench_automation(&mut self, cx: &mut Context<Self>) {
        let dirty = Arc::new(AtomicBool::new(true));
        let in_flight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        cx.spawn(async move |this, cx| {
            let mut watched_roots: Vec<PathBuf> = Vec::new();
            let mut active_watcher: Option<RecommendedWatcher> = None;
            let mut ticks: u32 = 0;

            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                ticks = ticks.wrapping_add(1);

                let snapshot = this
                    .update(cx, |this, _| {
                        (
                            this.runtime.clone(),
                            this.workbench_state.folders.clone(),
                            this.workbench_state.assets.clone(),
                            this.workbench_state.workflows.clone(),
                            this.workbench_action_revisions(),
                            this.workbench_triggers.clone(),
                            this.settings.clone(),
                        )
                    })
                    .ok();
                let Some((runtime, folders, assets, workflows, actions, triggers, settings)) =
                    snapshot
                else {
                    break;
                };

                // Synchronize OS notify watcher with currently monitored workbench folders.
                let mut desired_roots: Vec<PathBuf> = folders
                    .iter()
                    .filter(|f| f.monitor && f.path.is_dir())
                    .map(|f| f.path.clone())
                    .collect();
                desired_roots.sort();
                desired_roots.dedup();
                if desired_roots != watched_roots {
                    active_watcher = None;
                    if !desired_roots.is_empty() {
                        let dirty_flag = dirty.clone();
                        if let Ok(mut watcher) = notify::recommended_watcher(
                            move |event: notify::Result<notify::Event>| {
                                if let Ok(ev) = event
                                    && matches!(
                                        ev.kind,
                                        EventKind::Create(_)
                                            | EventKind::Modify(_)
                                            | EventKind::Remove(_)
                                    )
                                {
                                    dirty_flag.store(true, Ordering::Relaxed);
                                }
                            },
                        ) {
                            for root in &desired_roots {
                                let _ = watcher.watch(root, RecursiveMode::Recursive);
                            }
                            active_watcher = Some(watcher);
                        }
                        dirty.store(true, Ordering::Relaxed);
                    }
                    watched_roots = desired_roots;
                }
                let _keep_watcher_alive = active_watcher.is_some();

                let check_folders = !watched_roots.is_empty()
                    && (dirty.swap(false, Ordering::Relaxed) || ticks.is_multiple_of(6));
                let check_schedule = ticks.is_multiple_of(6);
                if !check_folders && !check_schedule {
                    continue;
                }

                // 1. Scan monitored folders for newly stabilized audio files.
                let monitored_files = if check_folders {
                    let folders_bg = folders.clone();
                    runtime
                        .spawn_blocking(move || scan_monitored_folders(&folders_bg))
                        .await
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };

                if !monitored_files.is_empty() {
                    let existing: HashSet<PathBuf> = assets.iter().cloned().collect();
                    let newly_added: Vec<PathBuf> = monitored_files
                        .iter()
                        .filter(|p| !existing.contains(*p))
                        .cloned()
                        .collect();
                    if !newly_added.is_empty() {
                        let _ = this.update(cx, |this, cx| {
                            this.workbench_state.assets.extend(newly_added);
                            this.workbench_state.assets.sort();
                            this.workbench_state.assets.dedup();
                            this.workbench_persist(cx);
                            this.workbench_refresh_asset_metadata(cx);
                            cx.notify();
                        });
                    }
                }

                // 2. Collect due automatic / scheduled workflow runs.
                let now = Local::now();
                let now_unix = now_unix_secs();
                let local_hm = (now.hour(), now.minute());
                let today_ordinal = (now.year(), now.ordinal());
                let ledger = TriggerLedger::load();
                let mut pending_runs: Vec<(Workflow, Vec<PathBuf>, &'static str)> = Vec::new();

                for flow in &workflows {
                    let trigger = triggers.get(&flow.id);
                    if !trigger.is_active() {
                        continue;
                    }
                    if check_auto_trigger_eligibility(flow, &actions).is_err() {
                        continue;
                    }
                    {
                        let guard = in_flight.lock().unwrap_or_else(|e| e.into_inner());
                        if guard.contains(&flow.id) {
                            continue;
                        }
                    }

                    if check_folders && trigger.on_folder_change && !monitored_files.is_empty() {
                        let fresh: Vec<PathBuf> = monitored_files
                            .iter()
                            .filter(|p| ledger.needs_run(&flow.id, p))
                            .cloned()
                            .collect();
                        if !fresh.is_empty() {
                            pending_runs.push((flow.clone(), fresh, "目录监视"));
                            continue;
                        }
                    }

                    if check_schedule
                        && is_schedule_due(
                            &trigger,
                            now_unix,
                            local_hm,
                            today_ordinal,
                            local_ordinal_for(trigger.last_triggered_at),
                        )
                    {
                        let run_files = if flow.work_file_policy() == WorkFilePolicy::None {
                            Vec::new()
                        } else if !monitored_files.is_empty() {
                            monitored_files.clone()
                        } else {
                            assets.clone()
                        };
                        if flow.work_file_policy() == WorkFilePolicy::Required
                            && run_files.is_empty()
                        {
                            continue;
                        }
                        pending_runs.push((flow.clone(), run_files, "定时调度"));
                    }
                }

                // 3. Dispatch due background workflows without blocking GPUI.
                for (flow, run_files, reason) in pending_runs {
                    let flow_id = flow.id.clone();
                    {
                        let mut guard = in_flight.lock().unwrap_or_else(|e| e.into_inner());
                        if !guard.insert(flow_id.clone()) {
                            continue;
                        }
                    }
                    let actions_bg = actions.clone();
                    let settings_bg = settings.clone();
                    let in_flight_bg = in_flight.clone();
                    let task = runtime.spawn_blocking(move || {
                        let outcome =
                            run_background_flow(flow, actions_bg, run_files, settings_bg, reason);
                        let mut guard = in_flight_bg.lock().unwrap_or_else(|e| e.into_inner());
                        guard.remove(&flow_id);
                        outcome
                    });
                    let this_weak = this.clone();
                    cx.spawn(async move |cx| {
                        if let Ok(outcome) = task.await {
                            let _ = this_weak.update(cx, |this, cx| {
                                this.workbench_update_trigger(
                                    &outcome.workflow_id,
                                    |t| t.last_triggered_at = outcome.triggered_at,
                                    cx,
                                );
                                this.workbench_load_run_history(cx);
                                if let Some(err) = outcome.error {
                                    this.show_toast(
                                        &format!(
                                            "{}运行「{}」失败：{err}",
                                            outcome.reason, outcome.workflow_name
                                        ),
                                        true,
                                        cx,
                                    );
                                } else {
                                    this.show_toast(
                                        &format!(
                                            "{}完成「{}」（成功 {} · 跳过 {} · 失败 {}）",
                                            outcome.reason,
                                            outcome.workflow_name,
                                            outcome.succeeded,
                                            outcome.skipped,
                                            outcome.failed
                                        ),
                                        outcome.failed > 0,
                                        cx,
                                    );
                                }
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TriggerLedger, TriggerStore, WorkflowTrigger, check_auto_trigger_eligibility,
        is_schedule_due, parse_daily_hhmm,
    };
    use crate::workbench::{
        ActionImplementation, ActionInput, CustomAction, InputKind, Workflow, WorkflowStep,
    };

    #[test]
    fn daily_time_and_interval_schedule_due_logic() {
        assert_eq!(parse_daily_hhmm("03:05"), Some((3, 5)));
        assert_eq!(parse_daily_hhmm("23:59"), Some((23, 59)));
        assert_eq!(parse_daily_hhmm("24:00"), None);
        assert_eq!(parse_daily_hhmm("3:05"), None);

        let interval = WorkflowTrigger {
            schedule_enabled: true,
            schedule_interval_minutes: 30,
            last_triggered_at: 1000,
            ..Default::default()
        };
        assert!(!is_schedule_due(
            &interval,
            2000,
            (12, 0),
            (2026, 337),
            None
        ));
        assert!(is_schedule_due(&interval, 2800, (12, 0), (2026, 337), None));

        let daily = WorkflowTrigger {
            schedule_enabled: true,
            schedule_daily_time: Some("03:30".into()),
            ..Default::default()
        };
        assert!(!is_schedule_due(&daily, 5000, (3, 29), (2026, 337), None));
        assert!(is_schedule_due(&daily, 5000, (3, 30), (2026, 337), None));
        assert!(!is_schedule_due(
            &daily,
            5000,
            (4, 0),
            (2026, 337),
            Some((2026, 337))
        ));
        assert!(is_schedule_due(
            &daily,
            5000,
            (3, 30),
            (2026, 338),
            Some((2026, 337))
        ));
    }

    fn test_action(id: &str, name: &str, implementation: ActionImplementation) -> CustomAction {
        CustomAction {
            id: id.into(),
            name: name.into(),
            version: "1.0.0".into(),
            description: String::new(),
            group: String::new(),
            target: Default::default(),
            license: String::new(),
            category: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            output_labels: Default::default(),
            resource_scope: Default::default(),
            concurrency_policy: Default::default(),
            idempotent: false,
            error_policy: Default::default(),
            permissions: Vec::new(),
            implementation_hash: String::new(),
            required_capabilities: None,
            code: String::new(),
            implementation,
        }
    }

    #[test]
    fn eligibility_blocks_system_actions_review_output_and_missing_required_inputs() {
        let safe_action = test_action("test.safe", "Safe", ActionImplementation::AutoMatch);
        let sys_action = test_action("test.sys", "Sys", ActionImplementation::RunProgram);
        let actions = vec![safe_action, sys_action];

        let mut flow = Workflow {
            id: "f1".into(),
            name: "Auto".into(),
            enabled: true,
            steps: vec![WorkflowStep {
                id: "s1".into(),
                action_id: "test.safe".into(),
                enabled: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(check_auto_trigger_eligibility(&flow, &actions).is_ok());

        flow.steps[0].review_output = true;
        assert!(check_auto_trigger_eligibility(&flow, &actions).is_err());
        flow.steps[0].review_output = false;

        flow.runtime_inputs.push(ActionInput {
            id: "dir".into(),
            label: "输出目录".into(),
            kind: InputKind::Folder,
            required: true,
            advanced: false,
            default_value: None,
            placeholder: None,
            choices: Vec::new(),
            validation: None,
        });
        assert!(check_auto_trigger_eligibility(&flow, &actions).is_err());
        flow.runtime_inputs[0].default_value = Some("C:/Music".into());
        assert!(check_auto_trigger_eligibility(&flow, &actions).is_ok());

        flow.steps[0].action_id = "test.sys".into();
        assert!(check_auto_trigger_eligibility(&flow, &actions).is_err());
    }

    #[test]
    fn trigger_store_and_ledger_persist_and_prevent_retrigger_until_file_changes() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "musicdesk-trigger-test-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let audio = root.join("track.mp3");
        std::fs::write(&audio, b"initial").unwrap();

        let store_path = root.join("triggers.json");
        let mut store = TriggerStore::default();
        store.set(
            "flow-1".into(),
            WorkflowTrigger {
                on_folder_change: true,
                schedule_enabled: true,
                schedule_interval_minutes: 15,
                ..Default::default()
            },
        );
        store.save_at(&store_path).unwrap();
        let reloaded = TriggerStore::load_at(&store_path);
        assert!(reloaded.get("flow-1").on_folder_change);
        assert_eq!(reloaded.get("flow-1").schedule_interval_minutes, 15);

        let ledger_path = root.join("ledger.json");
        let mut ledger = TriggerLedger::default();
        assert!(ledger.needs_run("flow-1", &audio));
        ledger.record("flow-1", &audio);
        assert!(!ledger.needs_run("flow-1", &audio));
        ledger.save_at(&ledger_path).unwrap();

        let reloaded_ledger = TriggerLedger::load_at(&ledger_path);
        assert!(!reloaded_ledger.needs_run("flow-1", &audio));
        std::fs::write(&audio, b"modified-longer-content").unwrap();
        assert!(reloaded_ledger.needs_run("flow-1", &audio));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
