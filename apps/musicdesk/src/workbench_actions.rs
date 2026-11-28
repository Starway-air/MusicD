//! Executors for workflow steps.
//!
//! The workbench used to `match` on the action id in two places (preview and
//! plan building). Steps now resolve an executor from a registry, so adding a
//! built-in action means registering one implementation instead of editing the
//! match arms. Unknown ids keep reporting that no executor is installed.

use crate::library::TrackMetadata;
use crate::workbench::WorkflowStep;
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Everything an executor may read about the file it is applied to.
pub(crate) struct StepContext<'a> {
    pub current: &'a Path,
    pub step: &'a WorkflowStep,
    pub metadata: &'a TrackMetadata,
    pub duration_seconds: u64,
    pub size_bytes: u64,
}

/// Where the file should go and whether the source is consumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepOutcome {
    pub target: PathBuf,
    pub move_source: bool,
}

pub(crate) trait ActionExecutor: Send + Sync {
    #[allow(dead_code)]
    fn id(&self) -> &'static str;
    fn execute(&self, context: &StepContext<'_>) -> Result<StepOutcome>;
}

struct RenameFile;
struct MoveFile;
struct CopyFile;

impl ActionExecutor for RenameFile {
    fn id(&self) -> &'static str {
        "musicdesk.rename_file"
    }

    fn execute(&self, context: &StepContext<'_>) -> Result<StepOutcome> {
        let (target, move_source) = crate::workbench::rename_target(
            context.current,
            context.step,
            context.metadata,
            context.duration_seconds,
            context.size_bytes,
        )?;
        Ok(StepOutcome {
            target,
            move_source,
        })
    }
}

impl ActionExecutor for MoveFile {
    fn id(&self) -> &'static str {
        "musicdesk.move_file"
    }

    fn execute(&self, context: &StepContext<'_>) -> Result<StepOutcome> {
        let (target, move_source) = crate::workbench::directory_target(
            context.current,
            context.step,
            true,
            context.metadata,
            context.duration_seconds,
            context.size_bytes,
        )?;
        Ok(StepOutcome {
            target,
            move_source,
        })
    }
}

impl ActionExecutor for CopyFile {
    fn id(&self) -> &'static str {
        "musicdesk.copy_file"
    }

    fn execute(&self, context: &StepContext<'_>) -> Result<StepOutcome> {
        let (target, move_source) = crate::workbench::directory_target(
            context.current,
            context.step,
            false,
            context.metadata,
            context.duration_seconds,
            context.size_bytes,
        )?;
        Ok(StepOutcome {
            target,
            move_source,
        })
    }
}

#[cfg(test)]
fn registry() -> &'static [&'static dyn ActionExecutor] {
    static EXECUTORS: [&dyn ActionExecutor; 3] = [&RenameFile, &MoveFile, &CopyFile];
    &EXECUTORS
}

/// Finds the executor for an action id, if one is installed.
#[cfg(test)]
pub(crate) fn executor(id: &str) -> Option<&'static dyn ActionExecutor> {
    registry()
        .iter()
        .copied()
        .find(|executor| executor.id() == id)
}

/// Runs one step through the executor its declaration selects.
///
/// The action's stored implementation (not its id or any script text) decides
/// which operation runs, so editing the definition changes execution.
pub(crate) fn run(
    context: &StepContext<'_>,
    implementation: &crate::workbench::ActionImplementation,
) -> Result<StepOutcome> {
    use crate::workbench::ActionImplementation;
    let executor: &dyn ActionExecutor = match implementation {
        ActionImplementation::Rename { .. } => &RenameFile,
        ActionImplementation::Move { .. } => &MoveFile,
        ActionImplementation::Copy { .. } => &CopyFile,
        ActionImplementation::DirectorySnapshot => {
            bail!("目录快照必须在生成工作对象时运行")
        }
        ActionImplementation::Script { .. } => {
            bail!("脚本动作必须在动作宿主中执行：{}", context.step.action_id)
        }
        ActionImplementation::ParsePlaylist
        | ActionImplementation::DownloadTracks
        | ActionImplementation::AutoMatch
        | ActionImplementation::FilterAudio
        | ActionImplementation::RunProgram
        | ActionImplementation::PowerOperation => {
            bail!("该动作由流水线执行器直接运行：{}", context.step.action_id)
        }
        ActionImplementation::Unsupported => {
            bail!("动作没有可执行实现：{}", context.step.action_id)
        }
    };
    executor.execute(context)
}

/// Ids that are wired to an executor, for tests and status hints.
#[cfg(test)]
pub(crate) fn executable_ids() -> Vec<&'static str> {
    registry().iter().map(|executor| executor.id()).collect()
}

#[cfg(test)]
mod tests {
    use super::{StepContext, executable_ids, executor, run};
    use crate::library::TrackMetadata;
    use crate::workbench::WorkflowStep;

    fn step(action_id: &str) -> WorkflowStep {
        WorkflowStep {
            action_id: action_id.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_three_file_actions_are_registered() {
        let ids = executable_ids();
        assert!(ids.contains(&"musicdesk.rename_file"));
        assert!(ids.contains(&"musicdesk.move_file"));
        assert!(ids.contains(&"musicdesk.copy_file"));
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn uninstalled_actions_report_a_missing_executor() {
        let metadata = TrackMetadata::default();
        let step = step("musicdesk.shutdown");
        let context = StepContext {
            current: std::path::Path::new("a.mp3"),
            step: &step,
            metadata: &metadata,
            duration_seconds: 0,
            size_bytes: 0,
        };
        assert!(executor("musicdesk.shutdown").is_none());
        let error = run(
            &context,
            &crate::workbench::ActionImplementation::Unsupported,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("musicdesk.shutdown"), "{error}");
    }
}
