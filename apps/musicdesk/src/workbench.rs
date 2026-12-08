//! Versioned automation workspace data model and portable workflow bundles.
pub(crate) mod action_catalog;
pub(crate) mod action_source;
pub(crate) mod assistant;
mod auto_layout;
pub(crate) mod choice_options;
pub(crate) mod draft;
mod file_list;
pub(crate) mod flow_editor;
pub(crate) mod home;
pub(crate) mod input_defaults;
mod os_sandbox;
mod playlist_parsers;
mod storage;
pub(crate) mod triggers;
use crate::{theme_color, ui, workspace::label};
use anyhow::{Context as AnyhowContext, Result, bail};
use gpui::{prelude::*, *};
use gpui_component::{
    StyledExt,
    input::InputState,
    popup_menu::PopupMenuExt,
    scroll::{ScrollHandleOffsetable, ScrollbarAxis},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
pub use storage::{load_state, save_state};
#[cfg(test)]
pub(crate) use storage::{load_state_at, save_state_at};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FlowViewMode {
    #[default]
    Graph,
    List,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActionFilterMode {
    #[default]
    All,
    Builtin,
    Custom,
    Executable,
}

pub(crate) struct OutputPortEditor {
    pub id: Entity<InputState>,
    pub label: Entity<InputState>,
    pub kind: InputKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WorkbenchSplitter {
    HomePanels,
    FlowInspector,
    ChatDrawer,
    ActionSource,
}

#[derive(Clone, Debug)]
pub(crate) struct NodeDragState {
    pub flow_id: String,
    pub step_id: String,
    pub start_x: f32,
    pub start_y: f32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub moved: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct GraphPanState {
    pub start_x: f32,
    pub start_y: f32,
    pub origin_x: f32,
    pub origin_y: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct ActionPickerState {
    pub insert_at: Option<usize>,
    pub search_name: bool,
    pub search_id: bool,
    pub search_desc: bool,
    pub search_source: bool,
    pub group_filter: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PendingActionImport {
    pub actions: Vec<CustomAction>,
    pub preserve_groups: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionBatchBundle {
    pub format_version: u32,
    pub actions: Vec<CustomAction>,
}

pub(crate) struct WorkbenchUiState {
    pub action_selected_ids: HashSet<String>,
    pub action_selection_anchor: Option<String>,
    pub action_filter_mode: ActionFilterMode,
    pub action_filter_open: bool,
    pub action_group_filter: Option<String>,
    pub action_group_modal: Option<Vec<String>>,
    pub action_group_modal_input: Entity<InputState>,
    pub action_context_menu: Option<(String, Point<Pixels>)>,
    pub action_id_input: Entity<InputState>,
    pub action_version_input: Entity<InputState>,
    pub action_group_input: Entity<InputState>,
    pub action_desc_input: Entity<InputState>,
    pub action_source_input: Entity<crate::code_editor::CodeEditorState>,
    pub action_output_rows: Vec<OutputPortEditor>,
    pub action_source_error: Option<String>,
    action_source_check: Option<Task<()>>,
    pub action_syncing: bool,
    pub action_show_api_ref: bool,
    pub action_source_split: bool,
    pub action_picker: Option<ActionPickerState>,
    pub action_picker_query: Entity<InputState>,
    pub flow_view_mode: FlowViewMode,
    pub wiring_from: Option<(String, String)>,
    pub node_drag: Option<NodeDragState>,
    pub graph_pan: Option<GraphPanState>,
    pub step_drag_hover: Option<(String, bool)>,
    pub home_left_ratio: f32,
    pub flow_inspector_width: f32,
    pub flow_inspector_open: bool,
    flow_issues_open: bool,
    pending_step_fields: HashMap<String, HashMap<String, Entity<InputState>>>,
    pub step_parallelism_input: Entity<InputState>,
    pub flow_version_input: Entity<InputState>,
    pub step_advanced_expanded: HashSet<String>,
    pub graph_advanced_expanded: HashSet<String>,
    pub action_param_validation_expanded: HashSet<usize>,
    pub chat_drawer_width: f32,
    pub action_source_width: f32,
    pub active_splitter: Option<WorkbenchSplitter>,
    pub chat_anim_seq: usize,
    pub inspector_anim_seq: usize,
    pub action_anim_seq: usize,
    pub ai_tool_details: Vec<assistant::ToolCallDetail>,
    pub expanded_tool_calls: HashSet<String>,
    run_history: Option<Result<Vec<run_plan::RunHistoryEntry>, String>>,
    run_history_revision: usize,
    expanded_run: Option<usize>,
    run_log_limit: usize,
    clear_history_confirm: bool,
    pub _subscriptions: Vec<Subscription>,
}

impl WorkbenchUiState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<crate::MusicDesk>) -> Self {
        let action_id_input = crate::ui::wrapped_input(window, cx, 1, 2, "例如 user.my_action");
        let action_version_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 1.0.0"));
        let action_group_input =
            crate::ui::wrapped_input(window, cx, 1, 2, "留空为未分组，例如：整理 / 歌词 / 下载");
        let action_group_modal_input =
            crate::ui::wrapped_input(window, cx, 1, 2, "输入分组名称，留空移出分组");
        let action_picker_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索动作名称、标识、简介或源码…"));
        let action_desc_input =
            crate::ui::wrapped_input(window, cx, 2, 5, "简要说明这个动作的功能与输入输出");
        let step_parallelism_input = cx.new(|cx| InputState::new(window, cx).placeholder("继承"));
        let flow_version_input = ui::wrapped_input(window, cx, 1, 2, "1.0.0");
        let action_source_input = cx.new(|cx| {
            crate::code_editor::CodeEditorState::new("javascript", window, cx).placeholder(
                "/** @musicdesk-action ... */ async function run(ctx, item, input) { ... }",
            )
        });
        let s1 = cx.subscribe_in(
            &action_source_input,
            window,
            |this, _, event, window, cx| {
                if matches!(event, crate::code_editor::CodeEditorEvent::Change)
                    && !this.workbench_ui.action_syncing
                {
                    this.workbench_sync_from_source(window, cx);
                }
            },
        );
        let s2 = cx.subscribe_in(&action_id_input, window, |this, _, event, window, cx| {
            if matches!(event, gpui_component::input::InputEvent::Change)
                && !this.workbench_ui.action_syncing
                && !this
                    .workbench_ui
                    .action_source_input
                    .focus_handle(cx)
                    .is_focused(window)
            {
                this.workbench_sync_to_source(window, cx);
            }
        });
        let s3 = cx.subscribe_in(
            &action_version_input,
            window,
            |this, _, event, window, cx| {
                if matches!(event, gpui_component::input::InputEvent::Change)
                    && !this.workbench_ui.action_syncing
                    && !this
                        .workbench_ui
                        .action_source_input
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    this.workbench_sync_to_source(window, cx);
                }
            },
        );
        let s4 = cx.subscribe_in(&action_desc_input, window, |this, _, event, window, cx| {
            if matches!(event, gpui_component::input::InputEvent::Change)
                && !this.workbench_ui.action_syncing
                && !this
                    .workbench_ui
                    .action_source_input
                    .focus_handle(cx)
                    .is_focused(window)
            {
                this.workbench_sync_to_source(window, cx);
            }
        });
        let s5 = cx.subscribe_in(&action_group_input, window, |this, _, event, window, cx| {
            if matches!(event, gpui_component::input::InputEvent::Change)
                && !this.workbench_ui.action_syncing
                && !this
                    .workbench_ui
                    .action_source_input
                    .focus_handle(cx)
                    .is_focused(window)
            {
                this.workbench_sync_to_source(window, cx);
            }
        });
        Self {
            action_selected_ids: HashSet::new(),
            action_selection_anchor: None,
            action_filter_mode: ActionFilterMode::All,
            action_filter_open: false,
            action_group_filter: None,
            action_group_modal: None,
            action_group_modal_input,
            action_context_menu: None,
            action_id_input,
            action_version_input,
            action_group_input,
            action_desc_input,
            action_source_input,
            action_output_rows: Vec::new(),
            action_source_error: None,
            action_source_check: None,
            action_syncing: false,
            action_show_api_ref: false,
            action_source_split: true,
            action_picker: None,
            action_picker_query,
            flow_view_mode: FlowViewMode::Graph,
            wiring_from: None,
            node_drag: None,
            graph_pan: None,
            step_drag_hover: None,
            home_left_ratio: 0.44,
            flow_inspector_width: 360.,
            flow_inspector_open: true,
            flow_issues_open: false,
            pending_step_fields: HashMap::new(),
            step_parallelism_input,
            flow_version_input,
            step_advanced_expanded: HashSet::new(),
            graph_advanced_expanded: HashSet::new(),
            action_param_validation_expanded: HashSet::new(),
            chat_drawer_width: 330.,
            action_source_width: 480.,
            active_splitter: None,
            chat_anim_seq: 0,
            inspector_anim_seq: 0,
            action_anim_seq: 0,
            ai_tool_details: Vec::new(),
            expanded_tool_calls: HashSet::new(),
            run_history: None,
            run_history_revision: 0,
            expanded_run: None,
            run_log_limit: 100,
            clear_history_confirm: false,
            _subscriptions: vec![s1, s2, s3, s4, s5],
        }
    }
}

mod host_api;
mod input_validation;
mod run_plan;
mod run_view;
mod script_layout;
mod system_actions;
use run_plan::RunPlan;
pub(crate) use run_plan::RunResources;

pub const WORKFLOW_FORMAT_VERSION: u32 = 1;
pub const ACTION_PACKAGE_FORMAT_VERSION: u32 = 1;
const ACTION_SOURCE_LIMIT: usize = 1024 * 1024;
const ACTION_OUTPUT_LIMIT: usize = 256 * 1024;
const WORKBENCH_GROUP_ROW_HEIGHT: f32 = 40.;
const DIRECTORY_SNAPSHOT_ACTION: &str = "musicdesk.directory_snapshot";

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchCreateTemplateFlow {
    pub template_index: usize,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchAddAction {
    pub action_id: String,
    pub version: String,
    pub insert_at: Option<usize>,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetActionInputKind {
    pub index: usize,
    pub kind: InputKind,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetActionOutputKind {
    pub index: usize,
    pub kind: InputKind,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetActionKind {
    pub kind: ImplementationKind,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetActionTarget {
    pub target: ActionTarget,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetFlowInputKind {
    pub index: usize,
    pub kind: InputKind,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetFilePolicy {
    pub flow_id: String,
    pub policy: WorkFilePolicy,
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
pub(crate) enum WorkbenchTriggerAction {
    ToggleFolderWatch,
    ScheduleOff,
    ScheduleInterval(u32),
    ScheduleDaily(String),
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetTrigger {
    pub flow_id: String,
    pub action: WorkbenchTriggerAction,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchBindEdge {
    pub flow_id: String,
    pub from_step_id: String,
    pub from_output: String,
    pub to_step_id: String,
    pub to_input: String,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchToggleFlowInputRequired {
    pub index: usize,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchRemoveFlowInput {
    pub index: usize,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetChoice {
    pub input_id: String,
    pub value: String,
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchSetSortDirection {
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) enum WorkbenchAssetSort {
    Name,
    Type,
    Size,
    Modified,
    #[default]
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum WorkbenchReorderKind {
    Workflow,
    Step(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkbenchReorderDrag {
    kind: WorkbenchReorderKind,
    id: String,
}

struct WorkbenchDragPreview(String);

impl Render for WorkbenchDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(ui::metrics::RADIUS_CONTROL))
            .bg(ui::tokens::raised())
            .border_1()
            .border_color(ui::tokens::accent_line())
            .shadow_md()
            .opacity(0.96)
            .child(ui::icon("grip", 14., ui::tokens::accent()))
            .child(
                div()
                    .max_w(px(220.))
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(self.0.clone()),
            )
    }
}

#[derive(Clone)]
enum WorkbenchDisplayRow {
    Group(String, String, usize),
    Asset(PathBuf, String),
}

fn sticky_workbench_group(
    rows: &[WorkbenchDisplayRow],
    scroll_y: f32,
) -> Option<(String, String, usize, f32)> {
    if scroll_y <= 0. {
        return None;
    }
    let top_row = (scroll_y / WORKBENCH_GROUP_ROW_HEIGHT).floor() as usize;
    if matches!(rows.get(top_row), Some(WorkbenchDisplayRow::Group(..))) {
        return None;
    }
    let current_index = rows[..top_row.min(rows.len())]
        .iter()
        .rposition(|row| matches!(row, WorkbenchDisplayRow::Group(..)))?;
    let WorkbenchDisplayRow::Group(key, title, count) = &rows[current_index] else {
        return None;
    };
    let next_group_top =
        rows.iter()
            .enumerate()
            .skip(current_index + 1)
            .find_map(|(index, row)| {
                matches!(row, WorkbenchDisplayRow::Group(..))
                    .then_some(index as f32 * WORKBENCH_GROUP_ROW_HEIGHT)
            });
    let offset_y = next_group_top
        .map(|top| {
            (top - scroll_y - WORKBENCH_GROUP_ROW_HEIGHT).clamp(-WORKBENCH_GROUP_ROW_HEIGHT, 0.)
        })
        .unwrap_or(0.);
    Some((key.clone(), title.clone(), *count, offset_y))
}

pub(crate) struct ActionInputEditor {
    pub id: Entity<InputState>,
    pub label: Entity<InputState>,
    pub placeholder: Entity<InputState>,
    pub default_value: Entity<InputState>,
    pub choices: Entity<InputState>,
    validation: ValidationEditor,
    pub kind: InputKind,
    pub required: bool,
    pub(crate) advanced: bool,
    _subscriptions: Vec<Subscription>,
}

struct ValidationEditor {
    min: Entity<InputState>,
    max: Entity<InputState>,
    pattern: Entity<InputState>,
    message: Entity<InputState>,
    format: input_validation::FormatChoice,
    integer_only: bool,
}

impl ActionInputEditor {
    fn contains_field(&self, field: &Entity<InputState>) -> bool {
        [
            &self.id,
            &self.label,
            &self.placeholder,
            &self.default_value,
            &self.choices,
            &self.validation.min,
            &self.validation.max,
            &self.validation.pattern,
            &self.validation.message,
        ]
        .contains(&field)
    }

    fn to_input(&self, cx: &App) -> Result<ActionInput> {
        use input_validation::InputValidation;
        let read = |field: &Entity<InputState>| nonempty_input(field.read(cx).value().as_ref());
        let label = read(&self.label).unwrap_or_default();
        let mut rules = InputValidation::default();
        if self.kind == InputKind::Number {
            rules.min = read(&self.validation.min)
                .map(|text| text.parse())
                .transpose()
                .context("最小值必须是数字")?;
            rules.max = read(&self.validation.max)
                .map(|text| text.parse())
                .transpose()
                .context("最大值必须是数字")?;
            rules.integer_only = self.validation.integer_only;
        } else if input_validation::supports_text_rules(self.kind) {
            rules.min_length = read(&self.validation.min)
                .map(|text| text.parse())
                .transpose()
                .context("最短长度必须是非负整数")?;
            rules.max_length = read(&self.validation.max)
                .map(|text| text.parse())
                .transpose()
                .context("最长长度必须是非负整数")?;
            rules.format = self
                .validation
                .format
                .to_format(self.validation.pattern.read(cx).value().to_string());
        }
        rules.custom_error = read(&self.validation.message);
        Ok(ActionInput {
            id: read(&self.id).unwrap_or_default(),
            label,
            kind: self.kind,
            required: self.required,
            advanced: self.advanced,
            default_value: read(&self.default_value),
            placeholder: read(&self.placeholder),
            choices: if matches!(
                self.kind,
                InputKind::Choice | InputKind::MultiChoice | InputKind::File
            ) {
                input_defaults::split_choices(self.choices.read(cx).value().as_ref())
                    .map(str::to_string)
                    .collect()
            } else {
                Vec::new()
            },
            validation: (rules != InputValidation::default()).then_some(rules),
        })
    }
}

impl ActionTarget {
    fn label(self) -> &'static str {
        match self {
            Self::AudioFile => "音频文件",
            Self::Playlist => "歌单",
            Self::Workflow => "自动化流程",
            Self::MusicLibrary => "本地曲库",
            Self::System => "系统",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkbenchState {
    pub folders: Vec<WorkspaceFolder>,
    pub assets: Vec<PathBuf>,
    pub workflows: Vec<Workflow>,
    pub custom_actions: Vec<CustomAction>,
    pub action_history: Vec<CustomAction>,
    #[serde(default)]
    pub last_run_inputs: HashMap<String, HashMap<String, String>>,
    #[serde(skip)]
    pub generation: i64,
    #[serde(skip)]
    pub storage_error: Option<String>,
}

pub(crate) fn resolve_action<'a>(
    step: &WorkflowStep,
    actions: &'a [CustomAction],
) -> Option<&'a CustomAction> {
    actions.iter().find(|action| action.id == step.action_id)
}

impl WorkbenchState {
    fn action_library_items(&self) -> Vec<CustomAction> {
        let mut actions = builtin_action_ids()
            .into_iter()
            .filter_map(|id| {
                let default = current_builtin_definition(id)?;
                Some(
                    self.custom_actions
                        .iter()
                        .find(|action| action.id == id)
                        .cloned()
                        .unwrap_or(default),
                )
            })
            .collect::<Vec<_>>();
        actions.extend(
            self.custom_actions
                .iter()
                .filter(|action| !is_builtin_action_id(&action.id))
                .cloned(),
        );
        actions
    }
}

impl crate::MusicDesk {
    pub(crate) fn workbench_action_revisions(&self) -> Vec<CustomAction> {
        self.workbench_state.revisions()
    }

    fn workbench_action_library_items(&self) -> Vec<CustomAction> {
        self.workbench_state.action_library_items()
    }

    pub(crate) fn workbench_refresh_asset_metadata(&mut self, cx: &mut Context<Self>) {
        if self.workbench_metadata_loading {
            self.workbench_metadata_refresh_pending = true;
            return;
        }
        let missing = self
            .workbench_state
            .assets
            .iter()
            .filter(|path| !self.workbench_asset_metadata.contains_key(*path))
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            self.workbench_metadata_refresh_pending = false;
            return;
        }
        self.workbench_metadata_loading = true;
        self.workbench_metadata_refresh_pending = false;
        let task = self.runtime.spawn_blocking(move || {
            missing
                .into_iter()
                .map(|path| {
                    let value = fs::metadata(&path)
                        .ok()
                        .map(|metadata| {
                            let size = metadata.len();
                            let modified = metadata
                                .modified()
                                .ok()
                                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                                .map_or(0, |time| time.as_secs());
                            (size, modified)
                        })
                        .unwrap_or_default();
                    (path, value)
                })
                .collect::<HashMap<_, _>>()
        });
        cx.spawn(async move |this, cx| {
            let metadata = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(metadata) = metadata {
                    this.workbench_asset_metadata.extend(metadata);
                }
                this.workbench_metadata_loading = false;
                let refresh_pending = std::mem::take(&mut this.workbench_metadata_refresh_pending);
                if refresh_pending {
                    this.workbench_refresh_asset_metadata(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn workbench_sort_menu(&self) -> impl IntoElement {
        let selected = self.workbench_asset_sort;
        let descending = self.workbench_asset_sort_descending;
        ui::SelectButton::icon_only("workbench-sort-menu", "arrow-down-a-z", "排序方式").popup_menu(
            move |mut menu, _, _| {
                for (sort, label) in [
                    (WorkbenchAssetSort::Name, "文件名"),
                    (WorkbenchAssetSort::Type, "文件类型"),
                    (WorkbenchAssetSort::Size, "文件大小"),
                    (WorkbenchAssetSort::Modified, "修改时间"),
                    (WorkbenchAssetSort::Path, "路径"),
                ] {
                    menu = menu.menu_with_check(label, selected == sort, Box::new(sort));
                }
                menu.separator()
                    .menu_with_check(
                        "升序",
                        !descending,
                        Box::new(WorkbenchSetSortDirection { descending: false }),
                    )
                    .menu_with_check(
                        "降序",
                        descending,
                        Box::new(WorkbenchSetSortDirection { descending: true }),
                    )
            },
        )
    }

    pub(crate) fn workbench_dismiss_run(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(dialog) = self.workbench_run_dialog.as_mut() {
            if dialog.selecting_tracks {
                dialog.selecting_tracks = false;
                dialog.row_limit = 100;
                cx.notify();
            } else if !dialog.executing {
                self.workbench_run_dialog = None;
                cx.notify();
            }
            return true;
        }
        false
    }

    fn workbench_persist(&mut self, cx: &mut Context<Self>) {
        if self.workbench_draft.is_some() {
            return;
        }
        if let Err(error) = save_state(&mut self.workbench_state) {
            self.show_toast(&format!("工作台保存失败：{error}"), true, cx);
        }
    }

    pub(crate) fn workbench_set_file_policy(
        &mut self,
        event: &WorkbenchSetFilePolicy,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == event.flow_id)
        {
            flow.requires_files = event.policy == WorkFilePolicy::Required;
            flow.work_files = Some(event.policy);
            self.workbench_persist(cx);
            cx.notify();
        }
    }

    fn workbench_apply_candidate(
        &mut self,
        mut candidate: WorkbenchState,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.workbench_draft.is_none()
            && let Err(error) = save_state(&mut candidate)
        {
            self.show_toast(&format!("工作台保存失败：{error}"), true, cx);
            return false;
        }
        self.workbench_state = candidate;
        true
    }

    pub(crate) fn workbench_open_action_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench_show_catalog(cx);
        self.workbench_action_tab = None;
        self.workbench_action_filter
            .update(cx, |field, cx| field.set_value("", window, cx));
        cx.notify();
    }

    fn workbench_new_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workbench_action_tab = Some(action_catalog::DesignTab::Definition);
        self.workbench_action_selected_id = None;
        self.workbench_action_target = ActionTarget::AudioFile;
        self.workbench_action_input_rows.clear();
        self.workbench_ui.action_output_rows.clear();
        self.workbench_ui.action_source_error = None;
        self.workbench_ui.action_source_check = None;
        self.workbench_ui.action_syncing = true;
        let fresh_id = format!("user.action_{}", &new_id()[3..9]);
        self.workbench_action_name_input
            .update(cx, |input, cx| input.set_value("新动作", window, cx));
        self.workbench_ui.action_id_input.update(cx, |input, cx| {
            input.set_value(fresh_id.clone(), window, cx)
        });
        self.workbench_ui
            .action_version_input
            .update(cx, |input, cx| input.set_value("1.0.0", window, cx));
        self.workbench_ui
            .action_group_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.workbench_ui
            .action_desc_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let mut template = action_manifest_template();
        template.id = fresh_id;
        template.implementation = ActionImplementation::Script {
            source: script_template(),
        };
        template.code = script_template();
        template.required_capabilities = Some(vec![
            "rename".into(),
            "move".into(),
            "copy".into(),
            "skip".into(),
        ]);
        self.workbench_action_manifest_input
            .update(cx, |input, cx| {
                input.set_value(
                    serde_json::to_string_pretty(&template).unwrap_or_default(),
                    window,
                    cx,
                )
            });
        self.workbench_action_kind = ImplementationKind::Script;
        self.workbench_action_capabilities =
            vec!["rename".into(), "move".into(), "copy".into(), "skip".into()];
        self.workbench_action_template_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.workbench_action_script_input.update(cx, |input, cx| {
            input.set_value(script_template(), window, cx)
        });
        let full_source = action_source::render_action_source(&template);
        self.workbench_ui
            .action_source_input
            .update(cx, |input, cx| input.set_value(full_source, window, cx));
        self.workbench_ui.action_syncing = false;
        self.workbench_action_test_result.clear();
        cx.notify();
    }

    pub(crate) fn workbench_set_action_kind(
        &mut self,
        kind: ImplementationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench_action_kind = kind;
        if kind == ImplementationKind::Script
            && self
                .workbench_action_script_input
                .read(cx)
                .value()
                .trim()
                .is_empty()
        {
            self.workbench_action_script_input.update(cx, |input, cx| {
                input.set_value(script_template(), window, cx)
            });
        }
        cx.notify();
    }
    pub(crate) fn workbench_select_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = self
            .workbench_action_library_items()
            .into_iter()
            .find(|item| item.id == id)
        else {
            return;
        };
        self.workbench_action_selected_id = Some(id.to_string());
        self.workbench_action_tab = Some(action_catalog::DesignTab::Definition);
        self.workbench_action_target = action.target;
        self.workbench_action_capabilities =
            action.required_capabilities.clone().unwrap_or_else(|| {
                ["rename", "move", "copy", "skip"]
                    .map(String::from)
                    .to_vec()
            });
        self.workbench_ui.action_syncing = true;
        self.workbench_ui.action_source_error = None;
        self.workbench_ui.action_source_check = None;
        let manifest = CustomAction { ..action.clone() };
        self.workbench_action_manifest_input
            .update(cx, |input, cx| {
                input.set_value(
                    serde_json::to_string_pretty(&manifest).unwrap_or_default(),
                    window,
                    cx,
                )
            });
        self.workbench_action_name_input.update(cx, |input, cx| {
            input.set_value(action.name.clone(), window, cx)
        });
        self.workbench_ui.action_id_input.update(cx, |input, cx| {
            input.set_value(action.id.clone(), window, cx)
        });
        self.workbench_ui
            .action_version_input
            .update(cx, |input, cx| {
                input.set_value(action.version.clone(), window, cx)
            });
        self.workbench_ui
            .action_group_input
            .update(cx, |input, cx| {
                input.set_value(action.group.clone(), window, cx)
            });
        self.workbench_ui.action_desc_input.update(cx, |input, cx| {
            input.set_value(action.description.clone(), window, cx)
        });
        self.workbench_action_input_rows = action
            .inputs
            .iter()
            .map(|input| Self::action_input_editor(input, window, cx))
            .collect();
        self.workbench_ui.action_output_rows = action
            .outputs
            .iter()
            .map(|output| {
                let id_input = cx.new(|cx| InputState::new(window, cx).placeholder("输出标识"));
                id_input.update(cx, |s, cx| s.set_value(output.id.clone(), window, cx));
                let label_text = action
                    .output_labels
                    .get(&output.id)
                    .cloned()
                    .unwrap_or_else(|| output.id.clone());
                let label_input = cx.new(|cx| InputState::new(window, cx).placeholder("显示名称"));
                label_input.update(cx, |s, cx| s.set_value(label_text, window, cx));
                OutputPortEditor {
                    id: id_input,
                    label: label_input,
                    kind: output.kind,
                }
            })
            .collect();
        let (kind, template) = ImplementationKind::from_implementation(&action.implementation);
        self.workbench_action_kind = kind;
        let body = action_source::effective_script_body(&action);
        self.workbench_action_script_input
            .update(cx, |input, cx| input.set_value(body, window, cx));
        self.workbench_action_template_input
            .update(cx, |input, cx| input.set_value(template, window, cx));
        let full_source = action_source::render_action_source(&action);
        self.workbench_ui
            .action_source_input
            .update(cx, |input, cx| input.set_value(full_source, window, cx));
        self.workbench_ui.action_syncing = false;
        self.workbench_action_test_result.clear();
        cx.notify();
    }

    pub(crate) fn workbench_sync_to_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workbench_ui.action_syncing {
            return;
        }
        let Ok(action) = self.action_from_designer(cx) else {
            return;
        };
        let rendered = action_source::render_action_source(&action);
        if self
            .workbench_ui
            .action_source_input
            .read(cx)
            .value()
            .as_ref()
            == rendered.as_str()
        {
            return;
        }
        self.workbench_ui.action_syncing = true;
        self.workbench_ui.action_source_error = None;
        self.workbench_queue_source_check(&action, cx);
        self.workbench_ui
            .action_source_input
            .update(cx, |state, cx| {
                state.set_value(rendered, window, cx);
            });
        self.workbench_ui.action_syncing = false;
    }

    pub(crate) fn workbench_sync_from_source(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workbench_ui.action_syncing {
            return;
        }
        let source = self
            .workbench_ui
            .action_source_input
            .read(cx)
            .value()
            .to_string();
        let fallback = self.workbench_action_selected_id.as_deref().and_then(|id| {
            self.workbench_action_library_items()
                .into_iter()
                .find(|a| a.id == id)
        });
        match action_source::parse_action_source(&source, fallback.as_ref()) {
            Ok(parsed) => {
                self.workbench_queue_source_check(&parsed, cx);
                self.workbench_ui.action_syncing = true;
                self.workbench_ui.action_source_error = None;
                self.workbench_action_target = parsed.target;
                if self.workbench_action_inputs_from_editor(cx).as_ref().ok()
                    != Some(&parsed.inputs)
                {
                    self.workbench_action_input_rows = parsed
                        .inputs
                        .iter()
                        .map(|input| Self::action_input_editor(input, window, cx))
                        .collect();
                }
                let current_outputs = self.workbench_ui.action_output_rows.iter().map(|row| {
                    (
                        row.id.read(cx).value().to_string(),
                        row.kind,
                        row.label.read(cx).value().to_string(),
                    )
                });
                let parsed_outputs = parsed.outputs.iter().map(|output| {
                    (
                        output.id.clone(),
                        output.kind,
                        parsed
                            .output_labels
                            .get(&output.id)
                            .cloned()
                            .unwrap_or_else(|| output.id.clone()),
                    )
                });
                if !current_outputs.eq(parsed_outputs.clone()) {
                    self.workbench_ui.action_output_rows = parsed_outputs
                        .map(|(id, kind, label)| {
                            let id = cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("输出标识")
                                    .default_value(id)
                            });
                            let label = cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("显示名称")
                                    .default_value(label)
                            });
                            OutputPortEditor { id, label, kind }
                        })
                        .collect();
                }
                if self.workbench_action_name_input.read(cx).value().as_ref()
                    != parsed.name.as_str()
                {
                    let v = parsed.name.clone();
                    self.workbench_action_name_input
                        .update(cx, |s, cx| s.set_value(v, window, cx));
                }
                if self.workbench_ui.action_id_input.read(cx).value().as_ref() != parsed.id.as_str()
                {
                    let v = parsed.id.clone();
                    self.workbench_ui
                        .action_id_input
                        .update(cx, |s, cx| s.set_value(v, window, cx));
                }
                if self
                    .workbench_ui
                    .action_version_input
                    .read(cx)
                    .value()
                    .as_ref()
                    != parsed.version.as_str()
                {
                    let v = parsed.version.clone();
                    self.workbench_ui
                        .action_version_input
                        .update(cx, |s, cx| s.set_value(v, window, cx));
                }
                if self
                    .workbench_ui
                    .action_group_input
                    .read(cx)
                    .value()
                    .as_ref()
                    != parsed.group.as_str()
                {
                    let v = parsed.group.clone();
                    self.workbench_ui
                        .action_group_input
                        .update(cx, |s, cx| s.set_value(v, window, cx));
                }
                if self
                    .workbench_ui
                    .action_desc_input
                    .read(cx)
                    .value()
                    .as_ref()
                    != parsed.description.as_str()
                {
                    let v = parsed.description.clone();
                    self.workbench_ui
                        .action_desc_input
                        .update(cx, |s, cx| s.set_value(v, window, cx));
                }
                if let Some(caps) = parsed.required_capabilities.clone() {
                    self.workbench_action_capabilities = caps;
                }
                if let Ok(manifest) = serde_json::to_string_pretty(&parsed) {
                    self.workbench_action_manifest_input
                        .update(cx, |input, cx| {
                            input.set_value(manifest, window, cx);
                        });
                }
                let (kind, template) =
                    ImplementationKind::from_implementation(&parsed.implementation);
                self.workbench_action_kind = kind;
                if kind == ImplementationKind::Script
                    && self.workbench_action_script_input.read(cx).value().as_ref()
                        != template.as_str()
                {
                    self.workbench_action_script_input
                        .update(cx, |s, cx| s.set_value(template, window, cx));
                }
                self.workbench_ui.action_syncing = false;
                cx.notify();
            }
            Err(err) => {
                self.workbench_ui.action_source_check = None;
                self.workbench_ui.action_source_error = Some(format!("{err:#}"));
                cx.notify();
            }
        }
    }

    fn workbench_queue_source_check(&mut self, action: &CustomAction, cx: &mut Context<Self>) {
        let ActionImplementation::Script { source } = &action.implementation else {
            self.workbench_ui.action_source_check = None;
            return;
        };
        let code = source.clone();
        let runtime = self.runtime.clone();
        self.workbench_ui.action_source_check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let result = runtime
                .spawn_blocking(move || {
                    run_action_worker(
                        ActionWorkerRequest {
                            code,
                            item: serde_json::Value::Null,
                            items: Vec::new(),
                            input: serde_json::Value::Null,
                            dry_run: true,
                            syntax_only: true,
                            policy: Default::default(),
                        },
                        2,
                        ACTION_OUTPUT_LIMIT,
                        6,
                        "动作语法检查",
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.workbench_ui.action_source_check = None;
                this.workbench_ui.action_source_error = result
                    .map_err(anyhow::Error::from)
                    .and_then(|result| result)
                    .err()
                    .map(|error| format!("{error:#}"));
                cx.notify();
            });
        }));
    }

    fn check_designer_source(&self) -> Result<()> {
        if self.workbench_ui.action_source_check.is_some() {
            bail!("正在检查动作源码，请稍候");
        }
        if let Some(error) = &self.workbench_ui.action_source_error {
            bail!("{error}");
        }
        Ok(())
    }

    fn workbench_format_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let proposal = self.check_designer_source().and_then(|_| {
            let action = self.action_from_designer(cx)?;
            let body = action_source::effective_script_body(&action);
            if body.len() > ACTION_SOURCE_LIMIT {
                bail!("动作脚本超过整理大小上限");
            }
            let usage = script_layout::analyze(&body)?;
            let script = matches!(action.implementation, ActionImplementation::Script { .. })
                .then(|| script_layout::format_body(&body))
                .transpose()?;
            Ok((action.inputs, usage, script))
        });
        let (inputs, usage, script) = match proposal {
            Ok(proposal) => proposal,
            Err(error) => {
                self.show_toast(&format!("暂无法按脚本整理：{error:#}"), true, cx);
                return;
            }
        };

        let mut order: Vec<_> = (0..inputs.len()).collect();
        order.sort_by_key(|&index| {
            (
                is_advanced_input(&inputs[index]),
                usage.position(&inputs[index].id),
            )
        });
        let previous_rows = std::mem::take(&mut self.workbench_action_input_rows);
        let previous_expansion =
            std::mem::take(&mut self.workbench_ui.action_param_validation_expanded);
        let mut rows: Vec<_> = previous_rows.into_iter().map(Some).collect();
        self.workbench_action_input_rows = order
            .iter()
            .map(|&index| rows[index].take().unwrap())
            .collect();
        self.workbench_ui.action_param_validation_expanded = order
            .iter()
            .enumerate()
            .filter_map(|(position, original)| {
                previous_expansion.contains(original).then_some(position)
            })
            .collect();
        if let Some(script) = script {
            self.workbench_ui.action_syncing = true;
            self.workbench_action_script_input
                .update(cx, |editor, cx| editor.set_value(script, window, cx));
            self.workbench_ui.action_syncing = false;
        }
        self.workbench_sync_to_source(window, cx);
        self.show_toast(
            &format!("已按脚本整理 {} 项参数与源码排版", inputs.len()),
            false,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn workbench_duplicate_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut action) = self
            .workbench_action_library_items()
            .into_iter()
            .find(|item| item.id == id)
        else {
            return;
        };
        action.id = format!("user.copy_{}", &new_id()[3..9]);
        action.name = format!("{}（副本）", action.name);
        let mut candidate = self.workbench_state.clone();
        if candidate.install_revision(action.clone(), true).is_ok()
            && self.workbench_apply_candidate(candidate, cx)
        {
            self.workbench_select_action(&action.id, window, cx);
            self.show_toast("已复制为新自定义动作", false, cx);
            cx.notify();
        }
    }

    pub(crate) fn workbench_delete_actions(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let custom_ids: Vec<String> = ids
            .iter()
            .filter(|id| !is_builtin_action_id(id))
            .cloned()
            .collect();
        if custom_ids.is_empty() {
            self.show_toast("内置动作不支持删除，可使用「恢复出厂默认」", false, cx);
            return;
        }
        let usages =
            crate::packages::analyze_action_delete_usages(&custom_ids, &self.workbench_state);
        if !usages.is_empty() {
            self.package_ui.clear_uninstall_stage();
            self.package_ui.action_delete_pending = Some((custom_ids, usages));
            self.open_overlay(crate::overlays::Overlay::PackageUninstall, cx);
            return;
        }
        self.workbench_force_delete_actions(&custom_ids, cx);
    }

    pub(crate) fn workbench_force_delete_actions(
        &mut self,
        custom_ids: &[String],
        cx: &mut Context<Self>,
    ) {
        let mut candidate = self.workbench_state.clone();
        let before = candidate.custom_actions.len();
        candidate
            .custom_actions
            .retain(|a| !custom_ids.contains(&a.id));
        let removed = before - candidate.custom_actions.len();
        if removed > 0 && self.workbench_apply_candidate(candidate, cx) {
            for id in custom_ids {
                self.workbench_ui.action_selected_ids.remove(id);
                crate::packages::on_action_deleted(id);
            }
            self.show_toast(&format!("已删除 {removed} 个自定义动作"), false, cx);
            cx.notify();
        }
    }

    pub(crate) fn workbench_add_action_output(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let idx = self.workbench_ui.action_output_rows.len() + 1;
        let id_input = cx.new(|cx| InputState::new(window, cx).placeholder("输出标识"));
        id_input.update(cx, |s, cx| s.set_value(format!("out_{idx}"), window, cx));
        let label_input = cx.new(|cx| InputState::new(window, cx).placeholder("显示名称"));
        label_input.update(cx, |s, cx| s.set_value(format!("输出 {idx}"), window, cx));
        self.workbench_ui.action_output_rows.push(OutputPortEditor {
            id: id_input,
            label: label_input,
            kind: InputKind::Text,
        });
        self.workbench_sync_to_source(window, cx);
        cx.notify();
    }

    pub(crate) fn workbench_remove_action_output(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.workbench_ui.action_output_rows.len() {
            self.workbench_ui.action_output_rows.remove(index);
            self.workbench_sync_to_source(window, cx);
            cx.notify();
        }
    }

    fn action_from_designer(&self, cx: &App) -> Result<CustomAction> {
        let mut action: CustomAction = serde_json::from_str(
            self.workbench_action_manifest_input
                .read(cx)
                .value()
                .as_ref(),
        )
        .unwrap_or_else(|_| action_manifest_template());
        let edited_id = self
            .workbench_ui
            .action_id_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if !edited_id.is_empty() {
            action.id = edited_id;
        }
        let edited_version = self
            .workbench_ui
            .action_version_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if !edited_version.is_empty() {
            action.version = edited_version;
        }
        action.group = self
            .workbench_ui
            .action_group_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        action.description = self
            .workbench_ui
            .action_desc_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        action.name = self
            .workbench_action_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        action.target = self.workbench_action_target;
        action.required_capabilities = match (&action.implementation, self.workbench_action_kind) {
            (ActionImplementation::DirectorySnapshot, ImplementationKind::Script) => {
                (!self.workbench_action_capabilities.is_empty())
                    .then(|| self.workbench_action_capabilities.clone())
            }
            (ActionImplementation::DirectorySnapshot, _) => Some(vec!["directory_snapshot".into()]),
            (_, ImplementationKind::Rename) => Some(vec!["rename".into()]),
            (_, ImplementationKind::Move) => Some(vec!["move".into()]),
            (_, ImplementationKind::Copy) => Some(vec!["copy".into()]),
            (_, ImplementationKind::ParsePlaylist) => Some(vec!["parse_playlist".into()]),
            (_, ImplementationKind::DownloadTracks) => Some(vec!["download_tracks".into()]),
            (_, ImplementationKind::AutoMatch) => Some(vec!["auto_match".into()]),
            (_, ImplementationKind::FilterAudio) => Some(vec!["filter_audio".into()]),
            (_, ImplementationKind::RunProgram) => Some(vec!["run_program".into()]),
            (_, ImplementationKind::PowerOperation) => Some(vec!["shutdown".into()]),
            (_, ImplementationKind::Script) => (!self.workbench_action_capabilities.is_empty())
                .then(|| self.workbench_action_capabilities.clone()),
        };
        action.inputs = self.workbench_action_inputs_from_editor(cx)?;
        action.outputs = self
            .workbench_ui
            .action_output_rows
            .iter()
            .filter_map(|row| {
                let id = row.id.read(cx).value().trim().to_string();
                (!id.is_empty()).then_some(ActionOutput { id, kind: row.kind })
            })
            .collect();
        action.output_labels = self
            .workbench_ui
            .action_output_rows
            .iter()
            .filter_map(|row| {
                let id = row.id.read(cx).value().trim().to_string();
                let label = row.label.read(cx).value().trim().to_string();
                (!id.is_empty() && !label.is_empty()).then_some((id, label))
            })
            .collect();
        if (action.implementation != ActionImplementation::DirectorySnapshot
            || self.workbench_action_kind == ImplementationKind::Script)
            && !matches!(
                self.workbench_action_kind,
                ImplementationKind::ParsePlaylist
                    | ImplementationKind::DownloadTracks
                    | ImplementationKind::AutoMatch
                    | ImplementationKind::FilterAudio
                    | ImplementationKind::RunProgram
                    | ImplementationKind::PowerOperation
            )
        {
            let source = if self.workbench_action_kind == ImplementationKind::Script {
                self.workbench_action_script_input
                    .read(cx)
                    .value()
                    .to_string()
            } else {
                self.workbench_action_template_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string()
            };
            if source.trim().is_empty() {
                bail!("执行实现不能为空");
            }
            action.implementation = self.workbench_action_kind.build(source.clone());
            action.code = if self.workbench_action_kind == ImplementationKind::Script {
                source
            } else {
                String::new()
            };
            action.implementation_hash =
                implementation_digest(&action.code, &action.implementation);
        }
        validate_action(&action)?;
        Ok(action)
    }

    pub(crate) fn workbench_import_from_library(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = if !self.selected_paths.is_empty() {
            self.selected_paths.iter().cloned().collect()
        } else {
            self.library_paths.clone()
        };
        if paths.is_empty() {
            self.show_toast(
                "本地曲库当前没有可导入的歌曲（可在曲库中选中歌曲后导入）",
                true,
                cx,
            );
            return;
        }
        let mut next = self.workbench_state.clone();
        let mut added = 0usize;
        let existing: HashSet<PathBuf> = next.assets.iter().cloned().collect();
        for path in paths {
            if crate::domain::supported_audio_path(&path) && !existing.contains(&path) {
                next.assets.push(path);
                added += 1;
            }
        }
        if added == 0 {
            self.show_toast("所选曲库歌曲均已在工作文件中", false, cx);
            return;
        }
        if self.workbench_apply_candidate(next, cx) {
            self.workbench_refresh_asset_metadata(cx);
            self.show_toast(
                &format!("已从本地曲库导入 {added} 首歌曲到工作文件"),
                false,
                cx,
            );
        }
        cx.notify();
    }

    pub(crate) fn workbench_restore_builtin_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.workbench_action_selected_id.clone() else {
            return;
        };
        if !is_builtin_action_id(&id) {
            return;
        }
        let mut candidate = self.workbench_state.clone();
        candidate.custom_actions.retain(|item| item.id != id);
        if self.workbench_apply_candidate(candidate, cx) {
            self.workbench_select_action(&id, window, cx);
            self.workbench_action_test_result = "已恢复内置出厂默认定义".into();
            self.show_toast("已恢复内置动作出厂默认定义", false, cx);
            cx.notify();
        }
    }

    pub(crate) fn workbench_restore_builtin_actions(
        &mut self,
        ids: &[String],
        cx: &mut Context<Self>,
    ) {
        let builtins: Vec<String> = ids
            .iter()
            .filter(|id| is_builtin_action_id(id))
            .cloned()
            .collect();
        if builtins.is_empty() {
            return;
        }
        let mut candidate = self.workbench_state.clone();
        let before = candidate.custom_actions.len();
        candidate
            .custom_actions
            .retain(|item| !builtins.contains(&item.id));
        let restored = before - candidate.custom_actions.len();
        if restored > 0 && self.workbench_apply_candidate(candidate, cx) {
            self.show_toast(
                &format!("已恢复 {restored} 个内置动作的出厂默认定义"),
                false,
                cx,
            );
        } else {
            self.show_toast("所选内置动作当前已是出厂默认定义", false, cx);
        }
        cx.notify();
    }

    fn workbench_save_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut action = match self
            .check_designer_source()
            .and_then(|_| self.action_from_designer(cx))
        {
            Ok(action) => action,
            Err(error) => {
                self.show_toast(&format!("动作定义无效：{error:#}"), true, cx);
                return;
            }
        };
        let id = action.id.clone();
        if action.version.trim().is_empty() {
            action.version = new_id();
        }
        let mut candidate = self.workbench_state.clone();
        if let Err(error) = candidate.install_revision(action, true) {
            self.show_toast(&error.to_string(), true, cx);
            return;
        }
        if !self.workbench_apply_candidate(candidate, cx) {
            return;
        }
        self.workbench_select_action(&id, window, cx);
        if let Some(step_id) = self.workbench_selected_step.clone() {
            self.workbench_select_step(&step_id, window, cx);
        }
        cx.notify();
    }

    fn action_input_editor(
        input: &ActionInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ActionInputEditor {
        fn make_input(
            placeholder: &'static str,
            value: String,
            window: &mut Window,
            cx: &mut Context<crate::MusicDesk>,
        ) -> Entity<InputState> {
            let entity = crate::ui::wrapped_input(window, cx, 1, 3, placeholder);
            entity.update(cx, |state, cx| state.set_value(value, window, cx));
            entity
        }
        let rules = input.validation.clone().unwrap_or_default();
        let (format, pattern) = input_validation::FormatChoice::from_format(rules.format.as_ref());
        let numeric = input.kind == InputKind::Number;
        let mut editor = ActionInputEditor {
            id: make_input("参数 ID", input.id.clone(), window, cx),
            label: make_input("显示名称", input.label.clone(), window, cx),
            placeholder: make_input(
                "用户输入提示（可选）",
                input.placeholder.clone().unwrap_or_default(),
                window,
                cx,
            ),
            default_value: make_input(
                "默认值（可选）",
                input.default_value.clone().unwrap_or_default(),
                window,
                cx,
            ),
            choices: make_input(
                "选项以 | 分隔（可写 实际值=中文别名）",
                input.choices.join(" | "),
                window,
                cx,
            ),
            validation: ValidationEditor {
                min: make_input(
                    "留空不限",
                    if numeric {
                        rules.min.map(|v| v.to_string())
                    } else {
                        rules.min_length.map(|v| v.to_string())
                    }
                    .unwrap_or_default(),
                    window,
                    cx,
                ),
                max: make_input(
                    "留空不限",
                    if numeric {
                        rules.max.map(|v| v.to_string())
                    } else {
                        rules.max_length.map(|v| v.to_string())
                    }
                    .unwrap_or_default(),
                    window,
                    cx,
                ),
                pattern: make_input("例如 album- 或 *.flac", pattern.to_owned(), window, cx),
                message: make_input(
                    "留空使用默认提示",
                    rules.custom_error.unwrap_or_default(),
                    window,
                    cx,
                ),
                format,
                integer_only: rules.integer_only,
            },
            kind: input.kind,
            required: input.required,
            advanced: input.advanced,
            _subscriptions: Vec::new(),
        };
        for field in [
            &editor.id,
            &editor.label,
            &editor.placeholder,
            &editor.default_value,
            &editor.choices,
            &editor.validation.min,
            &editor.validation.max,
            &editor.validation.pattern,
            &editor.validation.message,
        ] {
            editor._subscriptions.push(cx.subscribe_in(
                field,
                window,
                |this, field, event, window, cx| {
                    if matches!(event, gpui_component::input::InputEvent::Change) {
                        if this
                            .workbench_action_input_rows
                            .iter()
                            .any(|row| row.contains_field(field))
                        {
                            this.workbench_sync_to_source(window, cx);
                        }
                        cx.notify();
                    }
                },
            ));
        }
        editor
    }

    fn workbench_action_inputs_from_editor(&self, cx: &App) -> Result<Vec<ActionInput>> {
        self.workbench_action_input_rows
            .iter()
            .map(|input| input.to_input(cx))
            .collect()
    }

    fn workbench_add_action_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.workbench_action_input_rows.len() + 1;
        let input = ActionInput {
            id: format!("parameter_{index}"),
            label: format!("参数 {index}"),
            kind: InputKind::Text,
            required: false,
            advanced: false,
            default_value: None,
            placeholder: Some("请输入内容".into()),
            validation: None,
            choices: Vec::new(),
        };
        self.workbench_action_input_rows
            .push(Self::action_input_editor(&input, window, cx));
        cx.notify();
    }

    fn workbench_remove_action_input(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.workbench_action_input_rows.len() {
            self.workbench_action_input_rows.remove(index);
            cx.notify();
        }
    }

    fn workbench_move_action_input(
        &mut self,
        index: usize,
        target: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !reorder_item(&mut self.workbench_action_input_rows, index, target) {
            return;
        }
        let expanded = &mut self.workbench_ui.action_param_validation_expanded;
        let index_expanded = expanded.remove(&index);
        let target_expanded = expanded.remove(&target);
        if index_expanded {
            expanded.insert(target);
        }
        if target_expanded {
            expanded.insert(index);
        }
        self.workbench_sync_to_source(window, cx);
        cx.notify();
    }

    pub(crate) fn workbench_set_action_input_kind(
        &mut self,
        index: usize,
        kind: InputKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_action_input_rows.get_mut(index) {
            if input.kind != kind && (input.kind == InputKind::Number || kind == InputKind::Number)
            {
                for field in [&input.validation.min, &input.validation.max] {
                    field.update(cx, |state, cx| state.set_value("", window, cx));
                }
            }
            input.kind = kind;
            self.workbench_sync_to_source(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn workbench_set_action_output_kind(
        &mut self,
        index: usize,
        kind: InputKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(output) = self.workbench_ui.action_output_rows.get_mut(index) {
            output.kind = kind;
            self.workbench_sync_to_source(window, cx);
            cx.notify();
        }
    }

    fn workbench_toggle_action_input_required(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(input) = self.workbench_action_input_rows.get_mut(index) {
            input.required = !input.required;
            cx.notify();
        }
    }

    fn workbench_toggle_action_input_advanced(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(input) = self.workbench_action_input_rows.get_mut(index) {
            input.advanced = !input.advanced;
            cx.notify();
        }
    }

    fn workbench_flow_inputs_from_editor(&self, cx: &App) -> Result<Vec<ActionInput>> {
        self.workbench_flow_input_rows
            .iter()
            .map(|input| input.to_input(cx))
            .collect()
    }

    fn workbench_add_flow_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.workbench_flow_input_rows.len() + 1;
        let input = ActionInput {
            id: format!("input_{index}"),
            label: format!("输入 {index}"),
            kind: InputKind::Text,
            required: false,
            advanced: false,
            default_value: None,
            placeholder: Some("运行时填写".into()),
            validation: None,
            choices: Vec::new(),
        };
        self.workbench_flow_input_rows
            .push(Self::action_input_editor(&input, window, cx));
        cx.notify();
    }

    pub(crate) fn workbench_remove_flow_input(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.workbench_flow_input_rows.len() {
            self.workbench_flow_input_rows.remove(index);
            cx.notify();
        }
    }

    /// Opens the native picker for a File/Folder parameter and writes the
    /// absolute path back into that parameter's input.
    pub(super) fn workbench_pick_parameter_path_ext(
        field: Entity<InputState>,
        directory: bool,
        extensions: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = if directory {
            crate::folder_dialog::build(window)
        } else if !extensions.is_empty() {
            let exts: Vec<&str> = extensions.iter().map(String::as_str).collect();
            crate::folder_dialog::build(window).add_filter("指定文件类型", &exts)
        } else {
            crate::folder_dialog::build(window).add_filter("所有文件", &["*"])
        };
        cx.spawn_in(window, async move |_, cx| {
            let path = if directory {
                dialog
                    .pick_folder()
                    .await
                    .map(|folder| folder.path().to_owned())
            } else {
                dialog.pick_file().await.map(|file| file.path().to_owned())
            };
            if let Some(path) = path {
                let text = path.display().to_string();
                let _ = field.update_in(cx, |state, window, cx| state.set_value(text, window, cx));
            }
        })
        .detach();
    }

    fn workbench_pick_parameter_path(
        field: Entity<InputState>,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::workbench_pick_parameter_path_ext(field, directory, &[], window, cx);
    }
    pub(crate) fn workbench_set_flow_input_kind(
        &mut self,
        index: usize,
        kind: InputKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_flow_input_rows.get_mut(index) {
            input.kind = kind;
            cx.notify();
        }
    }

    pub(crate) fn workbench_toggle_flow_input_required(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_flow_input_rows.get_mut(index) {
            input.required = !input.required;
            cx.notify();
        }
    }

    pub(crate) fn workbench_toggle_flow_input_advanced(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_flow_input_rows.get_mut(index) {
            input.advanced = !input.advanced;
            cx.notify();
        }
    }

    pub(crate) fn workbench_load_flow_inputs(
        &mut self,
        flow: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench_ui
            .flow_version_input
            .update(cx, |input, cx| {
                input.set_value(flow.version.clone(), window, cx);
            });
        self.workbench_flow_input_rows = flow
            .runtime_inputs
            .iter()
            .map(|input| Self::action_input_editor(input, window, cx))
            .collect();
    }

    fn workbench_export_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.workbench_action_selected_id.as_deref().and_then(|id| {
            self.workbench_action_library_items()
                .into_iter()
                .find(|item| item.id == id)
        }) else {
            self.show_toast("先选择一个已保存的动作", false, cx);
            return;
        };
        let code_text = action_source::render_action_source(&action);
        let dialog =
            crate::folder_dialog::build(window).set_file_name(format!("{}.mdaction.js", action.id));
        cx.spawn(async move |this, cx| {
            let result = if let Some(file) = dialog.save_file().await {
                std::fs::write(file.path(), code_text.as_bytes()).map_err(anyhow::Error::from)
            } else {
                Ok(())
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.show_toast("动作代码文件已导出", false, cx),
                Err(error) => this.show_toast(&format!("动作导出失败：{error}"), true, cx),
            });
        })
        .detach();
    }

    pub(crate) fn workbench_action_groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = self
            .workbench_action_library_items()
            .into_iter()
            .map(|a| a.group.trim().to_string())
            .filter(|g| !g.is_empty())
            .collect();
        groups.sort();
        groups.dedup();
        groups
    }

    pub(crate) fn workbench_set_actions_group(
        &mut self,
        ids: &[String],
        group: &str,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let group = group.trim().to_string();
        let all = self.workbench_action_library_items();
        let mut candidate = self.workbench_state.clone();
        let mut changed = 0usize;
        for id in ids {
            let Some(mut action) = all.iter().find(|a| &a.id == id).cloned() else {
                continue;
            };
            if action.group == group {
                continue;
            }
            action.group = group.clone();
            if let Some(pos) = candidate.custom_actions.iter().position(|a| a.id == *id) {
                candidate.custom_actions[pos] = action;
            } else {
                candidate.custom_actions.push(action);
            }
            changed += 1;
        }
        if changed > 0 && self.workbench_apply_candidate(candidate, cx) {
            let msg = if group.is_empty() {
                format!("已将 {changed} 个动作移出分组")
            } else {
                format!("已将 {changed} 个动作移至分组「{group}」")
            };
            self.show_toast(&msg, false, cx);
            cx.notify();
        }
    }

    pub(crate) fn workbench_open_action_picker(
        &mut self,
        insert_at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench_ui
            .action_picker_query
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.workbench_ui.action_picker = Some(ActionPickerState {
            insert_at,
            search_name: true,
            search_id: true,
            search_desc: true,
            search_source: false,
            group_filter: None,
        });
        cx.notify();
    }

    pub(crate) fn workbench_export_selected_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected: Vec<_> = self
            .workbench_action_library_items()
            .into_iter()
            .filter(|a| self.workbench_ui.action_selected_ids.contains(&a.id))
            .collect();
        if selected.is_empty() {
            return;
        }
        if selected.len() == 1 {
            let action = &selected[0];
            let code_text = action_source::render_action_source(action);
            let dialog = crate::folder_dialog::build(window)
                .set_file_name(format!("{}.mdaction.js", action.id));
            cx.spawn(async move |this, cx| {
                let result = if let Some(file) = dialog.save_file().await {
                    std::fs::write(file.path(), code_text.as_bytes()).map_err(anyhow::Error::from)
                } else {
                    Ok(())
                };
                let _ = this.update(cx, |this, cx| match result {
                    Ok(()) => this.show_toast("动作代码文件已导出", false, cx),
                    Err(error) => this.show_toast(&format!("动作导出失败：{error}"), true, cx),
                });
            })
            .detach();
            return;
        }
        let bundle = ActionBatchBundle {
            format_version: ACTION_PACKAGE_FORMAT_VERSION,
            actions: selected.clone(),
        };
        let bytes = match serde_json::to_vec_pretty(&bundle) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.show_toast(&format!("批量导出失败：{error}"), true, cx);
                return;
            }
        };
        let count = selected.len();
        let dialog = crate::folder_dialog::build(window)
            .set_file_name(format!("musicdesk-actions-{count}.mdactions.json"));
        cx.spawn(async move |this, cx| {
            let result = if let Some(file) = dialog.save_file().await {
                std::fs::write(file.path(), bytes)
                    .map(|()| true)
                    .map_err(anyhow::Error::from)
            } else {
                Ok(false)
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(false) => {}
                Ok(true) => this.show_toast(
                    &format!("已批量导出 {count} 个动作包（保留原分组信息）"),
                    false,
                    cx,
                ),
                Err(error) => this.show_toast(&format!("批量导出失败：{error}"), true, cx),
            });
        })
        .detach();
    }

    fn workbench_import_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_unified_import(window, cx);
    }

    fn render_action_import_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.workbench_pending_action_import.as_ref() else {
            return div().into_any_element();
        };
        let count = pending.actions.len();
        let preserve_groups = pending.preserve_groups;
        let conflicts = pending
            .actions
            .iter()
            .filter_map(|action| {
                let mut action = action.clone();
                if !preserve_groups {
                    action.group.clear();
                }
                self.workbench_state.action_import_conflict(&action)
            })
            .collect::<Vec<_>>();
        let force = !conflicts.is_empty();
        let has_any_group = pending.actions.iter().any(|a| !a.group.trim().is_empty());
        let existing_count = pending
            .actions
            .iter()
            .filter(|a| {
                self.workbench_state
                    .custom_actions
                    .iter()
                    .any(|item| item.id == a.id)
            })
            .count();
        let title = if count == 1 {
            if existing_count > 0 {
                "审阅动作更新"
            } else {
                "审阅动作安装"
            }
        } else {
            "审阅批量动作导入"
        };
        let subtitle = if count == 1 {
            format!("{} · {}", pending.actions[0].name, pending.actions[0].id)
        } else {
            format!(
                "共 {count} 个动作（新增 {} · 覆盖更新 {}）",
                count - existing_count,
                existing_count
            )
        };
        ui::modal_scrim("workbench-action-import-review")
            .children(ui::layout_probe("workbench-action-import-review"))
            .child(ui::dialog_entrance(
                "workbench-action-import-entrance",
                ui::dialog_panel()
                    .w_full()
                    .max_w(px(540.))
                    .max_h(px(560.))
                    .child(ui::dialog_header(
                        title,
                        Some(subtitle),
                        Some(
                            ui::icon_button("workbench-action-import-close", "x", "取消导入")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_pending_action_import = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px(px(20.))
                            .py(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .when(has_any_group, |d| {
                                d.child(
                                    ui::check_toggle(
                                        "action-import-preserve-groups",
                                        "保留原分组",
                                        preserve_groups,
                                    )
                                    .w_full()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            if let Some(p) =
                                                this.workbench_pending_action_import.as_mut()
                                            {
                                                p.preserve_groups = !p.preserve_groups;
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .max_h(px(310.))
                                    .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .children(pending.actions.iter().enumerate().map(|(i, a)| {
                                        let exists = self
                                            .workbench_state
                                            .custom_actions
                                            .iter()
                                            .any(|item| item.id == a.id);
                                        let group_tag = if a.group.trim().is_empty() {
                                            "未分组".to_string()
                                        } else if preserve_groups {
                                            format!("分组：{}", a.group)
                                        } else {
                                            format!("原分组：{} → 未分组", a.group)
                                        };
                                        div()
                                            .id(("action-import-row", i))
                                            .p_2()
                                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                                            .bg(ui::tokens::raised())
                                            .border_1()
                                            .border_color(ui::tokens::border_soft())
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(format!(
                                                                "{} ({})",
                                                                a.name, a.id
                                                            )),
                                                    )
                                                    .child(label(if exists {
                                                        "覆盖更新"
                                                    } else {
                                                        "新增安装"
                                                    })),
                                            )
                                            .child(label(format!(
                                                "v{} · {} · {}",
                                                a.version,
                                                group_tag,
                                                action_execution_status(a)
                                            )))
                                    })),
                            ),
                    )
                    .child(ui::dialog_footer(
                        force.then(|| format!("版本未提高，内容有差异。{}", conflicts.join("；"))),
                        vec![
                            ui::button("workbench-action-import-cancel", "取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_pending_action_import = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                            ui::primary_button(
                                "workbench-action-import-confirm",
                                "check",
                                if force {
                                    "强制覆盖"
                                } else if count == 1 {
                                    if existing_count > 0 {
                                        "替换动作"
                                    } else {
                                        "安装动作"
                                    }
                                } else {
                                    "确认批量导入"
                                },
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.workbench_confirm_action_import(force, window, cx)
                            }))
                            .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }

    fn workbench_confirm_action_import(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.workbench_pending_action_import.take() else {
            return;
        };
        let count = pending.actions.len();
        let first_id = pending.actions.first().map(|a| a.id.clone());
        let mut candidate = self.workbench_state.clone();
        for mut action in pending.actions {
            if !pending.preserve_groups {
                action.group.clear();
            }
            if let Err(error) = candidate.install_imported_action(action, force) {
                self.show_toast(&error.to_string(), true, cx);
                return;
            }
        }
        if !self.workbench_apply_candidate(candidate, cx) {
            return;
        }
        if count == 1
            && let Some(id) = first_id
        {
            self.workbench_action_selected_id = Some(id.clone());
            self.workbench_select_action(&id, window, cx);
            self.show_toast("动作已安装", false, cx);
        } else {
            self.show_toast(&format!("已批量导入 {count} 个动作"), false, cx);
            cx.notify();
        }
    }

    fn render_flow_import_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(bundle) = self.workbench_pending_flow_import.as_ref() else {
            return div().into_any_element();
        };
        let actions = bundle
            .custom_actions
            .iter()
            .filter(|incoming| {
                !self.workbench_action_revisions().iter().any(|installed| {
                    installed.id == incoming.id && installed.version == incoming.version
                })
            })
            .map(|action| {
                let permissions = if action.permissions.is_empty() {
                    "无声明权限".to_owned()
                } else {
                    action
                        .permissions
                        .iter()
                        .map(|permission| permission.label())
                        .collect::<Vec<_>>()
                        .join("、")
                };
                format!(
                    "{} · {} · {} · {}\n{} · {} · {}",
                    action.name,
                    action.id,
                    action.version,
                    action.license,
                    action.target.label(),
                    action_execution_status(action),
                    permissions
                )
            })
            .collect::<Vec<_>>();
        let action_summary = if actions.is_empty() {
            "不包含需要安装的新动作".to_owned()
        } else {
            actions.join("\n\n")
        };
        let flow_summary = bundle
            .workflows
            .iter()
            .map(|flow| flow.name.as_str())
            .collect::<Vec<_>>()
            .join("、");
        let conflicts = self.workbench_state.flow_import_conflicts(bundle);
        let force = !conflicts.is_empty();
        ui::modal_scrim("workbench-flow-import-review")
            .children(ui::layout_probe("workbench-flow-import-review"))
            .child(ui::dialog_entrance(
                "workbench-flow-import-entrance",
                ui::dialog_panel()
                    .w_full()
                    .max_w(px(540.))
                    .max_h(px(520.))
                    .child(ui::dialog_header(
                        "审阅流程包导入",
                        Some(format!(
                            "{} 条流程 · {} 个待安装动作",
                            flow_summary,
                            actions.len()
                        )),
                        Some(
                            ui::icon_button("workbench-flow-import-close", "x", "取消导入")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_pending_flow_import = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .max_h(px(320.))
                            .px(px(20.))
                            .py(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(format!("流程：{flow_summary}")))
                            .when(force, |view| {
                                view.child(label(format!(
                                    "版本未提高，内容有差异。{}",
                                    conflicts.join("；")
                                )))
                            })
                            .child(label("包含的动作"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .child(label(action_summary)),
                            ),
                    )
                    .child(ui::dialog_footer(
                        None,
                        vec![
                            ui::button("workbench-flow-import-cancel", "取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_pending_flow_import = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                            ui::primary_button(
                                "workbench-flow-import-confirm",
                                "check",
                                if force {
                                    "强制覆盖"
                                } else {
                                    "安装并导入"
                                },
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.workbench_confirm_flow_import(force, cx)
                            }))
                            .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }

    fn workbench_confirm_flow_import(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(bundle) = self.workbench_pending_flow_import.take() else {
            return;
        };
        let mut candidate = self.workbench_state.clone();
        let selected = bundle.workflows.last().map(|flow| flow.id.clone());
        if let Err(error) = candidate.install_imported_bundle(bundle, force) {
            self.show_toast(&error.to_string(), true, cx);
            return;
        }
        if !self.workbench_apply_candidate(candidate, cx) {
            return;
        }
        self.workbench_selected = selected;
        self.show_toast("流程包已导入", false, cx);
        cx.notify();
    }

    pub(crate) fn workbench_add_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workbench_begin_draft();
        let flow = Workflow::default();
        self.workbench_selected = Some(flow.id.clone());
        self.workbench_selected_step = None;
        self.workbench_open_editor(cx);
        let flow_for_inputs = flow.clone();
        self.workbench_state.workflows.push(flow);
        self.workbench_load_flow_inputs(&flow_for_inputs, window, cx);
        self.workbench_name_input
            .update(cx, |input, cx| input.set_value("新建流程", window, cx));
        let default_p = self.settings.workbench_default_parallelism.clamp(1, 64);
        if let Some(created) = self.workbench_state.workflows.last_mut() {
            created.parallelism = default_p;
        }
        self.workbench_parallelism_input.update(cx, |input, cx| {
            input.set_value(default_p.to_string(), window, cx)
        });
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn workbench_create_template_flow(
        &mut self,
        template_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut flow) = builtin_workflow_template(template_index) else {
            return;
        };
        flow.parallelism = self.settings.workbench_default_parallelism.clamp(1, 64);
        self.workbench_begin_draft();
        self.workbench_selected = Some(flow.id.clone());
        self.workbench_selected_step = None;
        self.workbench_open_editor(cx);
        let name = flow.name.clone();
        let parallelism = flow.parallelism.to_string();
        let flow_for_inputs = flow.clone();
        self.workbench_state.workflows.push(flow);
        self.workbench_load_flow_inputs(&flow_for_inputs, window, cx);
        self.workbench_name_input
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.workbench_parallelism_input
            .update(cx, |input, cx| input.set_value(parallelism, window, cx));
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn workbench_add_selected_action(
        &mut self,
        selection: &WorkbenchAddAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flow_id) = self.workbench_selected.clone() else {
            return;
        };
        if !self.workbench_save_parameter(cx) {
            return;
        }
        let Some(action) = self
            .workbench_action_library_items()
            .into_iter()
            .find(|action| action.id == selection.action_id && action.version == selection.version)
        else {
            self.show_toast("动作目录已更新，请重新选择", true, cx);
            return;
        };
        if let Some(reason) = action_block_reason(&action) {
            self.show_toast(reason, true, cx);
            return;
        }

        let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        else {
            return;
        };
        let step = step_from_action(&action);
        let step_id = step.id.clone();
        let index = step_insertion_index(flow.steps.len(), selection.insert_at);
        flow.steps.insert(index, step);
        self.workbench_selected_step = Some(step_id.clone());
        self.workbench_persist(cx);
        self.workbench_select_step(&step_id, window, cx);
        cx.notify();
    }

    pub(super) fn workbench_remove_step(
        &mut self,
        flow_id: &str,
        step_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.workbench_ui.pending_step_fields.remove(step_id);
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            flow.steps.retain(|step| step.id != step_id);
            flow.edges
                .retain(|edge| edge.from_step_id != step_id && edge.to_step_id != step_id);
            for step in &mut flow.steps {
                step.parameters.retain(|_, value| {
                    draft::step_output_binding(value)
                        .is_none_or(|(upstream, _)| upstream != step_id)
                });
            }
        }
        if self
            .workbench_ui
            .wiring_from
            .as_ref()
            .is_some_and(|(sid, _)| sid == step_id)
        {
            self.workbench_ui.wiring_from = None;
        }
        if self.workbench_selected_step.as_deref() == Some(step_id) {
            self.workbench_selected_step = None;
        }
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(super) fn workbench_toggle_step_enabled(
        &mut self,
        flow_id: &str,
        step_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(step) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter_mut().find(|step| step.id == step_id))
        {
            step.enabled = !step.enabled;
            self.workbench_persist(cx);
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn workbench_connect_edge(
        &mut self,
        flow_id: &str,
        from_step_id: &str,
        from_output: &str,
        to_step_id: &str,
        to_input: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revisions = self.workbench_action_revisions();
        let Some(flow_idx) = self
            .workbench_state
            .workflows
            .iter()
            .position(|flow| flow.id == flow_id)
        else {
            return;
        };
        let flow = &self.workbench_state.workflows[flow_idx];
        let Some(from_pos) = flow.steps.iter().position(|s| s.id == from_step_id) else {
            return;
        };
        let Some(to_pos) = flow.steps.iter().position(|s| s.id == to_step_id) else {
            return;
        };
        if from_pos >= to_pos {
            self.show_toast("只能从上游步骤的输出连接到下游步骤的输入", true, cx);
            return;
        }
        let from_kind = resolve_action(&flow.steps[from_pos], &revisions)
            .and_then(|a| a.outputs.iter().find(|o| o.id == from_output))
            .map(|o| o.kind);
        let to_kind = resolve_action(&flow.steps[to_pos], &revisions)
            .and_then(|a| a.inputs.iter().find(|i| i.id == to_input))
            .map(|i| i.kind);
        let (Some(from_kind), Some(to_kind)) = (from_kind, to_kind) else {
            self.show_toast("无法匹配目标输入或输出端口", true, cx);
            return;
        };
        let compat = action_source::check_port_compatibility(from_kind, to_kind);
        if !compat.is_usable() {
            self.show_toast(compat.label(), true, cx);
            return;
        }
        let flow = &mut self.workbench_state.workflows[flow_idx];
        flow.edges
            .retain(|edge| !(edge.to_step_id == to_step_id && edge.to_input == to_input));
        flow.edges.push(WorkflowEdge {
            id: new_id(),
            from_step_id: from_step_id.to_owned(),
            from_output: from_output.to_owned(),
            to_step_id: to_step_id.to_owned(),
            to_input: to_input.to_owned(),
        });
        if let Some(step) = flow.steps.get_mut(to_pos) {
            step.parameters.insert(
                to_input.to_owned(),
                serde_json::json!({
                    "$from": {
                        "step": from_step_id,
                        "output": from_output,
                    }
                }),
            );
        }
        self.workbench_ui.wiring_from = None;
        if self.workbench_selected_step.as_deref() == Some(to_step_id) {
            self.workbench_select_step(to_step_id, window, cx);
        }
        self.show_toast(&format!("已对接接口（{}）", compat.label()), false, cx);
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(super) fn workbench_disconnect_edge(
        &mut self,
        flow_id: &str,
        to_step_id: &str,
        to_input: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            flow.edges
                .retain(|edge| !(edge.to_step_id == to_step_id && edge.to_input == to_input));
            if let Some(step) = flow.steps.iter_mut().find(|s| s.id == to_step_id) {
                step.parameters.remove(to_input);
            }
            if self.workbench_selected_step.as_deref() == Some(to_step_id) {
                self.workbench_select_step(to_step_id, window, cx);
            }
            self.workbench_persist(cx);
            cx.notify();
        }
    }

    pub(super) fn workbench_auto_wire_flow(
        &mut self,
        flow_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revisions = self.workbench_action_revisions();
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        else {
            return;
        };
        let mut added = 0usize;
        let step_count = flow.steps.len();
        for to_idx in 1..step_count {
            let Some(to_action) = resolve_action(&flow.steps[to_idx], &revisions).cloned() else {
                continue;
            };
            let to_step_id = flow.steps[to_idx].id.clone();
            for input in &to_action.inputs {
                if flow.steps[to_idx]
                    .parameters
                    .get(&input.id)
                    .is_some_and(|v| {
                        draft::step_output_binding(v).is_some()
                            || draft::runtime_binding(v).is_some()
                    })
                {
                    continue;
                }
                let mut best: Option<(usize, String, action_source::PortCompatibility)> = None;
                for from_idx in (0..to_idx).rev() {
                    let Some(from_action) = resolve_action(&flow.steps[from_idx], &revisions)
                    else {
                        continue;
                    };
                    for output in &from_action.outputs {
                        let compat =
                            action_source::check_port_compatibility(output.kind, input.kind);
                        if !compat.is_usable() {
                            continue;
                        }
                        let is_better = match (&best, compat) {
                            (None, _) => true,
                            (Some((_, _, prev)), action_source::PortCompatibility::Exact)
                                if *prev != action_source::PortCompatibility::Exact =>
                            {
                                true
                            }
                            _ => false,
                        };
                        if is_better {
                            best = Some((from_idx, output.id.clone(), compat));
                        }
                    }
                    if matches!(best, Some((_, _, action_source::PortCompatibility::Exact))) {
                        break;
                    }
                }
                if let Some((from_idx, from_output, _)) = best {
                    let from_step_id = flow.steps[from_idx].id.clone();
                    flow.edges.retain(|edge| {
                        !(edge.to_step_id == to_step_id && edge.to_input == input.id)
                    });
                    flow.edges.push(WorkflowEdge {
                        id: new_id(),
                        from_step_id: from_step_id.clone(),
                        from_output: from_output.clone(),
                        to_step_id: to_step_id.clone(),
                        to_input: input.id.clone(),
                    });
                    flow.steps[to_idx].parameters.insert(
                        input.id.clone(),
                        serde_json::json!({
                            "$from": {
                                "step": from_step_id,
                                "output": from_output,
                            }
                        }),
                    );
                    added += 1;
                }
            }
        }
        if let Some(selected) = self.workbench_selected_step.clone() {
            self.workbench_select_step(&selected, window, cx);
        }
        self.workbench_persist(cx);
        if added > 0 {
            self.show_toast(&format!("已自动对接 {added} 条兼容接口"), false, cx);
        } else {
            self.show_toast("当前步骤之间没有新的可自动对接接口", false, cx);
        }
        cx.notify();
    }

    pub(crate) fn workbench_select_step(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == self.workbench_selected.as_deref())
            .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
            .cloned()
        else {
            return;
        };
        self.workbench_selected_step = Some(step.id.clone());
        self.workbench_ui
            .step_parallelism_input
            .update(cx, |state, cx| {
                state.set_value(
                    step.parallelism.map(|n| n.to_string()).unwrap_or_default(),
                    window,
                    cx,
                )
            });
        if let Some(fields) = self.workbench_ui.pending_step_fields.remove(step_id) {
            self.workbench_parameter_inputs = fields;
            cx.notify();
            return;
        }
        self.workbench_parameter_inputs.clear();
        for input in workflow_action_inputs(&step, &self.workbench_action_revisions()) {
            let initial = step
                .parameters
                .get(&input.id)
                .map(value_to_input_text)
                .or_else(|| action_input_default(&input).map(|value| value_to_input_text(&value)))
                .unwrap_or_default();
            let placeholder = input
                .placeholder
                .clone()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| input.label.clone());
            let entity = if matches!(input.kind, InputKind::Number | InputKind::Boolean) {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            } else {
                crate::ui::wrapped_input(window, cx, 1, 4, placeholder)
            };
            entity.update(cx, |state, cx| state.set_value(initial, window, cx));
            cx.observe(&entity, |_, _, cx| cx.notify()).detach();
            self.workbench_parameter_inputs.insert(input.id, entity);
        }
        cx.notify();
    }

    fn workbench_step_fields(
        &self,
        step: &WorkflowStep,
    ) -> Option<&HashMap<String, Entity<InputState>>> {
        if self.workbench_selected_step.as_deref() == Some(&step.id) {
            Some(&self.workbench_parameter_inputs)
        } else {
            self.workbench_ui.pending_step_fields.get(&step.id)
        }
    }

    pub(crate) fn workbench_set_choice(
        &mut self,
        input_id: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_parameter_inputs.get(input_id) {
            let value = value.to_string();
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        cx.notify();
    }

    fn workbench_move_step(
        &mut self,
        flow_id: &str,
        step_id: &str,
        down: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
            && let Some(index) = flow.steps.iter().position(|step| step.id == step_id)
        {
            let target = if down {
                index.saturating_add(1)
            } else {
                index.saturating_sub(1)
            };
            if target < flow.steps.len() {
                flow.steps.swap(index, target);
            }
        }
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn workbench_reorder_flow_at(
        &mut self,
        source: &str,
        target: &str,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        let from = self
            .workbench_state
            .workflows
            .iter()
            .position(|flow| flow.id == source);
        let to = self
            .workbench_state
            .workflows
            .iter()
            .position(|flow| flow.id == target);
        if let (Some(from), Some(to)) = (from, to) {
            let mut dest = if after { to + 1 } else { to };
            if from < dest {
                dest = dest.saturating_sub(1);
            }
            let dest = dest.min(self.workbench_state.workflows.len().saturating_sub(1));
            if reorder_item(&mut self.workbench_state.workflows, from, dest) {
                self.workbench_persist(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn workbench_reorder_flow_to_end(&mut self, source: &str, cx: &mut Context<Self>) {
        let len = self.workbench_state.workflows.len();
        if len < 2 {
            return;
        }
        if let Some(from) = self
            .workbench_state
            .workflows
            .iter()
            .position(|flow| flow.id == source)
            && reorder_item(&mut self.workbench_state.workflows, from, len - 1)
        {
            self.workbench_persist(cx);
            cx.notify();
        }
    }

    fn workbench_reorder_flow(&mut self, source: &str, target: &str, cx: &mut Context<Self>) {
        self.workbench_reorder_flow_at(source, target, false, cx);
    }

    pub(crate) fn workbench_reorder_step_at(
        &mut self,
        flow_id: &str,
        source: &str,
        target: &str,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            let from = flow.steps.iter().position(|step| step.id == source);
            let to = flow.steps.iter().position(|step| step.id == target);
            if let (Some(from), Some(to)) = (from, to) {
                let mut dest = if after { to + 1 } else { to };
                if from < dest {
                    dest = dest.saturating_sub(1);
                }
                let dest = dest.min(flow.steps.len().saturating_sub(1));
                if reorder_item(&mut flow.steps, from, dest) {
                    self.workbench_persist(cx);
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn workbench_reorder_step_to_end(
        &mut self,
        flow_id: &str,
        source: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            let len = flow.steps.len();
            if len >= 2
                && let Some(from) = flow.steps.iter().position(|step| step.id == source)
                && reorder_item(&mut flow.steps, from, len - 1)
            {
                self.workbench_persist(cx);
                cx.notify();
            }
        }
    }

    fn workbench_save_parameter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(flow_id) = self.workbench_selected.as_deref() else {
            return true;
        };
        let Some(step_id) = self.workbench_selected_step.as_deref() else {
            return true;
        };
        let Some(current_step) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
            .cloned()
        else {
            return true;
        };
        let mut parameters = serde_json::Map::new();
        for input in workflow_action_inputs(&current_step, &self.workbench_action_revisions()) {
            if let Some(value) = current_step.parameters.get(&input.id).filter(|v| {
                draft::runtime_binding(v).is_some() || draft::step_output_binding(v).is_some()
            }) {
                parameters.insert(input.id.clone(), value.clone());
                continue;
            }
            let text = self
                .workbench_parameter_inputs
                .get(&input.id)
                .map(|field| field.read(cx).value().to_string())
                .unwrap_or_default();
            match input_validation::field_value(&input, &text) {
                Ok(Some(value)) => {
                    parameters.insert(input.id, value);
                }
                Ok(None) => {}
                Err(error) => {
                    self.show_toast(&format!("{error:#}"), true, cx);
                    return false;
                }
            }
        }
        let revisions = self.workbench_action_revisions();
        if let Some(action) = resolve_action(&current_step, &revisions) {
            let candidate = WorkflowStep {
                parameters: parameters.clone(),
                ..self
                    .workbench_state
                    .workflows
                    .iter()
                    .find(|flow| flow.id == flow_id)
                    .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
                    .cloned()
                    .unwrap_or_default()
            };
            if let Err(error) = validate_step_parameters(&candidate, action) {
                self.show_toast(&format!("步骤参数无效：{error}"), true, cx);
                return false;
            }
        }
        let step_p_raw = self
            .workbench_ui
            .step_parallelism_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let step_parallelism = if step_p_raw.is_empty() {
            None
        } else {
            match step_p_raw.parse::<usize>() {
                Ok(n) if (1..=64).contains(&n) => Some(n),
                _ => {
                    self.show_toast("步骤并行度应为 1 到 64 的整数（留空继承流程）", true, cx);
                    return false;
                }
            }
        };
        if let Some(step) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter_mut().find(|step| step.id == step_id))
        {
            step.parameters = parameters;
            step.parallelism = step_parallelism;
            self.workbench_persist(cx);
            cx.notify();
        }
        true
    }

    /// First step of a run: ask for run-time inputs (when declared) and build a
    /// full preview before anything touches the disk.
    pub(crate) fn workbench_prepare_run(
        &mut self,
        flow_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == flow_id)
            .cloned()
        else {
            self.show_toast("流程已不存在", true, cx);
            return;
        };
        let files = match flow.work_file_policy() {
            WorkFilePolicy::None => Vec::new(),
            WorkFilePolicy::Optional | WorkFilePolicy::Required => self
                .workbench_state
                .assets
                .iter()
                .filter(|path| self.workbench_selected_assets.contains(*path))
                .cloned()
                .collect(),
        };
        if flow.work_file_policy() == WorkFilePolicy::Required && files.is_empty() {
            self.show_toast("请先在工作文件中选择要处理的音频文件", true, cx);
            return;
        }
        let remembered = self.workbench_state.last_run_inputs.get(&flow.id);
        let mut fields = HashMap::new();
        for input in &flow.runtime_inputs {
            let skip_remember =
                input.kind == InputKind::Url || input.id.contains("playlist") || input.id == "url";
            let mut value = (!skip_remember)
                .then(|| remembered.and_then(|map| map.get(&input.id)).cloned())
                .flatten()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| {
                    action_input_default(input)
                        .as_ref()
                        .map(value_to_input_text)
                        .unwrap_or_default()
                });
            if value.is_empty()
                && input.kind == InputKind::Folder
                && input.id == "output_dir"
                && !self.settings.download_directory.as_os_str().is_empty()
            {
                value = self
                    .settings
                    .download_directory
                    .to_string_lossy()
                    .into_owned();
            }
            let placeholder = input
                .placeholder
                .clone()
                .unwrap_or_else(|| input.label.clone());
            let entity = if matches!(input.kind, InputKind::Number | InputKind::Boolean) {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            } else {
                crate::ui::wrapped_input(window, cx, 1, 4, placeholder)
            };
            entity.update(cx, |state, cx| state.set_value(value, window, cx));
            cx.observe(&entity, |_, _, cx| cx.notify()).detach();
            fields.insert(input.id.clone(), entity);
        }
        let track_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("按歌名、歌手或专辑筛选曲目…"));
        cx.observe(&track_filter_input, |_, _, cx| cx.notify())
            .detach();
        self.workbench_run_dialog = Some(RunDialog {
            sample_action: None,
            id: new_id(),
            include_files: flow.work_file_policy() == WorkFilePolicy::Required || !files.is_empty(),
            flow,
            files,
            fields,
            plan: None,
            retry_plan: None,
            report: None,
            row_limit: 100,
            selecting_tracks: false,
            track_filter_input: Some(track_filter_input),
            result_filter: ResultRowFilter::All,
            output_review: None,
            show_steps: false,
            show_log: true,
            show_advanced_inputs: false,
            permission_confirmed: false,
            open_choice: None,
            busy: false,
            executing: false,
            progress: Arc::new(run_plan::RunProgress::default()),
            error: None,
        });
        cx.notify();
    }

    fn workbench_run_input_values(
        &self,
        cx: &App,
    ) -> Result<serde_json::Map<String, serde_json::Value>> {
        let Some(dialog) = self.workbench_run_dialog.as_ref() else {
            bail!("运行对话框已关闭");
        };
        let revisions = self.workbench_action_revisions();
        let mut values = serde_json::Map::new();
        for input in &dialog.flow.runtime_inputs {
            let raw = dialog
                .fields
                .get(&input.id)
                .map(|field| field.read(cx).value().to_string())
                .unwrap_or_default();
            if let Some(value) = run_input_value(dialog, input, &raw, &revisions)
                .with_context(|| format!("参数「{}」", input.label))?
            {
                values.insert(input.id.clone(), value);
            }
        }
        validate_action_input(
            &dialog.flow.runtime_inputs,
            &serde_json::Value::Object(values.clone()),
        )?;
        Ok(values)
    }

    fn workbench_preview_run(&mut self, cx: &mut Context<Self>) {
        if self
            .workbench_run_dialog
            .as_ref()
            .is_none_or(|dialog| dialog.busy)
        {
            return;
        }
        let inputs = match self.workbench_run_input_values(cx) {
            Ok(values) => values,
            Err(error) => {
                let revisions = self.workbench_action_revisions();
                let adv_err = self.workbench_run_dialog.as_ref().is_some_and(|dialog| {
                    dialog.flow.runtime_inputs.iter().any(|param| {
                        is_advanced_input(param)
                            && dialog.fields.get(&param.id).is_some_and(|field| {
                                run_input_value(
                                    dialog,
                                    param,
                                    field.read(cx).value().as_ref(),
                                    &revisions,
                                )
                                .is_err()
                            })
                    })
                });
                if let Some(dialog) = self.workbench_run_dialog.as_mut() {
                    if adv_err {
                        dialog.show_advanced_inputs = true;
                    }
                    dialog.error = Some(format!("{error:#}"));
                }
                cx.notify();
                return;
            }
        };
        let Some(dialog) = self.workbench_run_dialog.as_mut() else {
            return;
        };
        dialog.busy = true;
        dialog.error = None;
        dialog.plan = None;
        dialog.permission_confirmed = false;
        dialog.row_limit = 100;
        let dialog_id = dialog.id.clone();
        let sample_action = dialog.sample_action.clone();
        let flow = dialog.flow.clone();
        let files = if dialog.include_files {
            dialog.files.clone()
        } else {
            Vec::new()
        };
        let actions = self.workbench_action_revisions();
        let task = self.runtime.spawn_blocking(move || match sample_action {
            Some(action) => draft::action_sample_plan(&action, &inputs),
            None => RunPlan::prepare(&files, &flow, &actions, &inputs),
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(dialog) = this
                    .workbench_run_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == dialog_id)
                {
                    dialog.busy = false;
                    match result {
                        Ok(plan) => dialog.plan = Some(plan),
                        Err(error) => dialog.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn workbench_execute_from_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.workbench_run_dialog.as_ref() else {
            return;
        };
        if dialog.sample_action.is_some()
            || dialog.busy
            || dialog.report.is_some()
            || dialog.plan.as_ref().is_some_and(|plan| !plan.executable())
        {
            return;
        }
        let grant = dialog
            .plan
            .as_ref()
            .and_then(|plan| plan.grant(dialog.permission_confirmed));
        if dialog.plan.as_ref().is_some_and(RunPlan::high_risk) && grant.is_none() {
            return;
        }
        let inputs = self.workbench_run_input_values(cx);
        let actions = self.workbench_action_revisions();
        let adv_err = inputs.is_err()
            && self.workbench_run_dialog.as_ref().is_some_and(|dialog| {
                dialog.flow.runtime_inputs.iter().any(|param| {
                    is_advanced_input(param)
                        && dialog.fields.get(&param.id).is_some_and(|field| {
                            run_input_value(
                                dialog,
                                param,
                                field.read(cx).value().as_ref(),
                                &actions,
                            )
                            .is_err()
                        })
                })
            });
        let Some(dialog) = self.workbench_run_dialog.as_mut() else {
            return;
        };
        let inputs = match inputs {
            Ok(inputs) => inputs,
            Err(error) => {
                if adv_err {
                    dialog.show_advanced_inputs = true;
                }
                dialog.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        let reviewed = dialog.plan.take();
        let no_previous_preview = reviewed.is_none();
        dialog.permission_confirmed = false;
        let flow = dialog.flow.clone();
        let dialog_id = dialog.id.clone();
        let files = if dialog.include_files {
            dialog.files.clone()
        } else {
            Vec::new()
        };
        dialog.busy = true;
        dialog.executing = true;
        dialog.error = None;
        dialog.row_limit = 100;
        let progress = Arc::new(run_plan::RunProgress::interactive());
        progress.set_stage("正在预检输入和目标路径…");
        dialog.progress = progress.clone();
        self.workbench_ui.run_log_limit = 100;
        self.workbench_remember_run_inputs(&flow, &inputs, cx);
        cx.notify();
        let settings = self.settings.clone();
        let runtime = self.runtime.clone();
        let preflight = runtime.spawn_blocking({
            let flow = flow.clone();
            move || {
                if let Some(reviewed) = &reviewed {
                    reviewed.check_paths()?;
                }
                let mut plan = RunPlan::prepare(&files, &flow, &actions, &inputs);
                let playlist_changed = reviewed.is_some_and(|reviewed| {
                    if plan.playlist_tracks == reviewed.playlist_tracks {
                        plan.excluded_tracks = reviewed.excluded_tracks;
                        false
                    } else {
                        plan.download_stage.is_some()
                    }
                });
                let needs_selection = no_previous_preview
                    && plan.download_stage.is_some()
                    && !plan.playlist_tracks.is_empty();
                Ok::<_, anyhow::Error>((plan, playlist_changed, needs_selection))
            }
        });
        let poll_id = dialog_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let keep_going = this
                    .update_in(cx, |this, window, cx| {
                        let Some(dialog) = this
                            .workbench_run_dialog
                            .as_mut()
                            .filter(|d| d.id == poll_id && d.executing)
                        else {
                            return false;
                        };
                        dialog.update_output_review(window, cx);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let run_id = dialog_id.clone();
            let result = async {
                let (plan, playlist_changed, needs_selection) =
                    preflight.await.context("工作流预检任务异常")??;
                if progress.is_cancelled() {
                    bail!("任务已取消");
                }
                if playlist_changed
                    || needs_selection
                    || plan.requires_review()
                        && !grant
                            .as_ref()
                            .is_some_and(|grant| plan.matches_grant(grant))
                {
                    this.update(cx, |this, cx| {
                        if let Some(dialog) = this
                            .workbench_run_dialog
                            .as_mut()
                            .filter(|dialog| dialog.id == dialog_id)
                        {
                            dialog.plan = Some(plan);
                            dialog.busy = false;
                            dialog.executing = false;
                            dialog.permission_confirmed = false;
                            if playlist_changed {
                                dialog.error = Some("歌单曲目已变化，请重新确认选曲。".into());
                            }
                            cx.notify();
                        }
                    })?;
                    return Ok(None);
                }
                plan.check_errors()?;
                if !plan.executable() {
                    bail!("没有可执行的操作");
                }
                this.update(cx, |this, _| {
                    if this
                        .workbench_running_actions
                        .values()
                        .any(|running| running.conflicts(&plan.resources))
                    {
                        bail!("另一个运行正在读写相同路径，结束后可重试");
                    }
                    this.workbench_running_actions
                        .insert(run_id.clone(), plan.resources.clone());
                    this.workbench_busy = true;
                    Ok(())
                })??;
                let execution_flow = flow.clone();
                let retry_plan = plan.download_stage.clone().map(|stage| {
                    let mut retry = RunPlan::default();
                    retry.playlist_tracks = plan.playlist_tracks.clone();
                    retry.download_stage = Some(stage);
                    retry.operation_count = plan.operation_count;
                    retry
                });
                runtime
                    .spawn_blocking(move || {
                        let report = plan.execute_with_progress(
                            &execution_flow,
                            &progress,
                            Some(&settings),
                            grant.as_ref(),
                        )?;
                        Ok::<_, anyhow::Error>((report, retry_plan))
                    })
                    .await
                    .context("工作流执行任务异常")?
                    .map(Some)
            }
            .await;
            let (mut report, finished_plan) = match result {
                Ok(Some((report, plan))) => (report, plan),
                Ok(None) => return,
                Err(error) => (ExecutionReport::failure(error), None),
            };
            let entries = report.log_entries();
            let stats = [report.succeeded, report.skipped, report.failed];
            report.log_error = match runtime
                .spawn_blocking(move || {
                    append_run_log(&run_plan::run_log_path(), &flow, stats, &entries)
                })
                .await
            {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("无法保存运行日志：{error:#}")),
                Err(error) => Some(format!("无法保存运行日志：{error}")),
            };
            let _ = this.update(cx, |this, cx| {
                this.workbench_running_actions.remove(&run_id);
                this.workbench_busy = !this.workbench_running_actions.is_empty();
                let should_refresh_library = report.succeeded > 0
                    && report.output_dir.as_ref().is_some_and(|dir| {
                        this.settings
                            .library_folders
                            .iter()
                            .any(|folder| dir.starts_with(&folder.path))
                            || this
                                .settings
                                .library_directory
                                .as_ref()
                                .is_some_and(|lib_dir| dir.starts_with(lib_dir))
                    });
                if let Some(dialog) = this
                    .workbench_run_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == dialog_id)
                {
                    dialog.busy = false;
                    dialog.executing = false;
                    dialog.output_review = None;
                    dialog.result_filter = ResultRowFilter::All;
                    dialog.retry_plan = finished_plan;
                    dialog.report = Some(report);
                }
                if should_refresh_library {
                    this.scan_library(cx);
                }
                this.workbench_load_run_history(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn workbench_remember_run_inputs(
        &mut self,
        flow: &Workflow,
        inputs: &serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let mut saved = HashMap::new();
        for param in &flow.runtime_inputs {
            if param.kind == InputKind::Url || param.id.contains("playlist") || param.id == "url" {
                continue;
            }
            if let Some(val) = inputs.get(&param.id) {
                let text = value_to_input_text(val);
                if !text.trim().is_empty() {
                    saved.insert(param.id.clone(), text);
                }
            }
        }
        if !saved.is_empty() {
            self.workbench_state
                .last_run_inputs
                .insert(flow.id.clone(), saved);
            self.workbench_persist(cx);
        }
    }

    fn workbench_retry_failed_tracks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.workbench_run_dialog.as_mut() else {
            return;
        };
        if dialog.busy {
            return;
        }
        let failed: HashSet<usize> = dialog
            .report
            .as_ref()
            .map(|r| r.failed_track_indices.iter().copied().collect())
            .unwrap_or_default();
        if failed.is_empty() {
            return;
        }
        let Some(mut plan) = dialog.retry_plan.take() else {
            return;
        };
        if plan.download_stage.is_none() || plan.playlist_tracks.is_empty() {
            return;
        }
        plan.excluded_tracks = (0..plan.playlist_tracks.len())
            .filter(|idx| !failed.contains(idx))
            .collect();
        dialog.plan = Some(plan);
        dialog.report = None;
        dialog.error = None;
        dialog.result_filter = ResultRowFilter::All;
        dialog.selecting_tracks = false;
        self.workbench_execute_from_dialog(window, cx);
    }

    fn workbench_remove_asset_path(&mut self, path: &PathBuf, cx: &mut Context<Self>) {
        self.workbench_state.assets.retain(|asset| asset != path);
        self.workbench_selected_assets.remove(path);
        if self.workbench_selection_anchor.as_ref() == Some(path) {
            self.workbench_selection_anchor = None;
        }
        self.workbench_persist(cx);
        cx.notify();
    }

    fn workbench_import_external(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let runtime = self.runtime.clone();
        let task = runtime.spawn_blocking(move || {
            let mut folders = Vec::new();
            let mut files = Vec::new();
            for path in paths {
                if path.is_dir() {
                    let (folder, found) = collect_workspace_files(&path)?;
                    folders.push(folder);
                    files.extend(found);
                } else if is_workspace_file(&path) {
                    files.push(path);
                }
            }
            Ok::<_, anyhow::Error>((folders, files))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Ok((folders, files))) => {
                    for folder in folders {
                        if !this
                            .workbench_state
                            .folders
                            .iter()
                            .any(|item| item.path == folder)
                        {
                            this.workbench_state.folders.push(WorkspaceFolder {
                                path: folder,
                                monitor: false,
                            });
                        }
                    }
                    for file in files {
                        if !this.workbench_state.assets.contains(&file) {
                            this.workbench_state.assets.push(file);
                        }
                    }
                    this.workbench_refresh_asset_metadata(cx);
                    this.workbench_persist(cx);
                    cx.notify();
                }
                Ok(Err(error)) => this.show_toast(&format!("拖放导入失败：{error}"), true, cx),
                Err(error) => this.show_toast(&format!("拖放导入任务失败：{error}"), true, cx),
            });
        })
        .detach();
    }

    pub(crate) fn workbench_pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window).add_filter(
            "媒体与歌词",
            &[
                "mp3", "flac", "m4a", "ogg", "opus", "wav", "aiff", "lrc", "elrc", "spl", "ttml",
                "qrc", "krc", "srt", "ass", "txt",
            ],
        );
        cx.spawn(async move |this, cx| {
            let files = dialog.pick_files().await;
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(files) = files {
                    for file in files {
                        let path = file.path().to_owned();
                        if !this.workbench_state.assets.contains(&path) {
                            this.workbench_state.assets.push(path);
                        }
                    }
                    this.workbench_refresh_asset_metadata(cx);
                    this.workbench_persist(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn workbench_pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window);
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let picked = dialog.pick_folder().await;
            let paths = if let Some(folder) = picked {
                let root = folder.path().to_owned();
                runtime
                    .spawn_blocking(move || collect_workspace_files(&root))
                    .await
                    .ok()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(Ok((folder, paths))) = paths {
                    if !this
                        .workbench_state
                        .folders
                        .iter()
                        .any(|entry| entry.path == folder)
                    {
                        this.workbench_state.folders.push(WorkspaceFolder {
                            path: folder,
                            monitor: false,
                        });
                    }
                    for path in paths {
                        if !this.workbench_state.assets.contains(&path) {
                            this.workbench_state.assets.push(path);
                        }
                    }
                    this.workbench_refresh_asset_metadata(cx);
                    this.workbench_persist(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn workbench_rescan_folders(&mut self, cx: &mut Context<Self>) {
        let folders: Vec<PathBuf> = self
            .workbench_state
            .folders
            .iter()
            .map(|folder| folder.path.clone())
            .collect();
        if folders.is_empty() {
            self.show_toast("请先添加工作文件夹", false, cx);
            return;
        }
        self.workbench_import_external(folders, cx);
    }

    pub(crate) fn workbench_remove_work_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.workbench_state
            .folders
            .retain(|entry| entry.path != folder);
        self.workbench_state
            .assets
            .retain(|asset| !asset.starts_with(folder));
        self.workbench_selected_assets
            .retain(|asset| !asset.starts_with(folder));
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn render_workbench_folders_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().w_full().flex().flex_col().gap(px(8.)).p(px(20.));
        if self.workbench_state.folders.is_empty() {
            list = list.child(ui::empty_state(
                "folder",
                "尚未添加工作文件夹",
                "点击下方「+」添加目录，或直接拖入音频文件",
            ));
        } else {
            for (index, folder) in self.workbench_state.folders.iter().enumerate() {
                let path = folder.path.clone();
                let count = self
                    .workbench_state
                    .assets
                    .iter()
                    .filter(|asset| asset.starts_with(&path))
                    .count();
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| path.display().to_string());
                let remove_path = path.clone();
                list = list.child(
                    div()
                        .id(("workbench-folder-entry", index))
                        .w_full()
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .bg(ui::tokens::subtle())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(ui::icon("folder", 18., ui::tokens::accent()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .truncate()
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(ui::tokens::text_tertiary())
                                                .child(format!("{count} 项")),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ui::tokens::text_secondary())
                                        .truncate()
                                        .child(path.display().to_string()),
                                ),
                        )
                        .child(
                            ui::icon_button(
                                ("workbench-folder-remove", index),
                                "trash-2",
                                "移除文件夹",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.workbench_remove_work_folder(&remove_path, cx);
                                },
                            )),
                        ),
                );
            }
        }
        let panel = ui::dialog_panel()
            .id("workbench-folders-panel")
            .w(px(560.))
            .max_w(px((self.workspace_width - 48.).max(320.)))
            .max_h(px((self.workspace_height - 48.).max(320.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(ui::dialog_header(
                "管理工作文件夹",
                Some("托管目录内的音频同步显示，刷新仅补充新增文件".into()),
                Some(
                    ui::icon_button("workbench-folders-close", "x", "关闭")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_overlay(crate::overlays::Overlay::WorkbenchFolders, cx);
                        }))
                        .into_any_element(),
                ),
            ))
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .size_full()
                        .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                        .scrollable(ScrollbarAxis::Vertical)
                        .child(list),
                ),
            )
            .child(ui::dialog_footer(
                Some(format!(
                    "已托管 {} 个文件夹 · 工作文件 {} 项",
                    self.workbench_state.folders.len(),
                    self.workbench_state.assets.len()
                )),
                vec![
                    ui::icon_button("workbench-folders-add", "plus", "添加工作文件夹")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_pick_folder(window, cx);
                        }))
                        .into_any_element(),
                    ui::icon_button("workbench-folders-rescan", "refresh-cw", "刷新文件夹")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_rescan_folders(cx);
                        }))
                        .into_any_element(),
                    ui::icon_button_primary("workbench-folders-done", "check", "完成", true)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_overlay(crate::overlays::Overlay::WorkbenchFolders, cx);
                        }))
                        .into_any_element(),
                ],
            ));

        ui::modal_scrim("workbench-folders-scrim")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_overlay(crate::overlays::Overlay::WorkbenchFolders, cx);
                }),
            )
            .child(ui::dialog_entrance("workbench-folders-dialog", panel))
            .into_any_element()
    }

    pub(crate) fn workbench_resize_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let splitter = self.workbench_ui.active_splitter?;
        let cursor = CursorStyle::ResizeLeftRight;
        Some(
            deferred(
                div()
                    .id("workbench-splitter-resize-overlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(cursor)
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.workbench_ui.active_splitter = None;
                            cx.notify();
                            return;
                        }
                        let x = f32::from(event.position.x);
                        let sidebar = if this.settings.sidebar_open {
                            this.sidebar_actual_width
                        } else {
                            0.0
                        };
                        let content_x = (x - sidebar).max(0.0);
                        let content_w = (this.workspace_width).max(320.0);
                        match splitter {
                            WorkbenchSplitter::HomePanels => {
                                let gutter = if this.compact_layout { 12.0 } else { 24.0 };
                                let chat_w =
                                    if this.workbench_chat_open && this.workspace_width >= 1060. {
                                        this.workbench_ui.chat_drawer_width + 8.0
                                    } else {
                                        0.0
                                    };
                                let inner_w = (content_w - chat_w - gutter * 2.0).max(320.0);
                                let ratio = ((content_x - gutter) / inner_w).clamp(0.26, 0.72);
                                this.workbench_ui.home_left_ratio = ratio;
                            }
                            WorkbenchSplitter::FlowInspector => {
                                let chat_w = if this.workbench_chat_open {
                                    this.workbench_ui.chat_drawer_width
                                } else {
                                    0.0
                                };
                                let right_edge = (content_w - chat_w).max(320.0);
                                let width = (right_edge - content_x)
                                    .clamp(260.0, (right_edge - 260.0).max(260.0));
                                this.workbench_ui.flow_inspector_width = width;
                            }
                            WorkbenchSplitter::ChatDrawer => {
                                let width = (content_w - content_x)
                                    .clamp(250.0, (content_w * 0.62).max(280.0));
                                this.workbench_ui.chat_drawer_width = width;
                            }
                            WorkbenchSplitter::ActionSource => {
                                let right_edge = content_w.max(360.0);
                                let width = (right_edge - content_x)
                                    .clamp(300.0, (right_edge - 260.0).max(300.0));
                                this.workbench_ui.action_source_width = width;
                            }
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.workbench_ui.active_splitter = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.workbench_ui.active_splitter = None;
                            cx.notify();
                        }),
                    ),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    pub(crate) fn workbench_export_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| self.workbench_selected.as_deref() == Some(flow.id.as_str()))
            .cloned()
        else {
            self.show_toast("先选择一个流程", false, cx);
            return;
        };
        let bundle = match WorkflowBundle::from_workflow(&flow, &self.workbench_action_revisions())
        {
            Ok(bundle) => bundle,
            Err(error) => {
                self.show_toast(&format!("流程无法导出：{error}"), true, cx);
                return;
            }
        };
        let bytes = match bundle.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                self.show_toast(&format!("流程无法导出：{error}"), true, cx);
                return;
            }
        };
        let dialog =
            crate::folder_dialog::build(window).set_file_name(format!("{}.mdflow.json", flow.name));
        cx.spawn(async move |this, cx| {
            let picked = dialog.save_file().await;
            let result = if let Some(file) = picked {
                std::fs::write(file.path(), bytes).map_err(anyhow::Error::from)
            } else {
                Ok(())
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.show_toast("流程已导出", false, cx),
                Err(error) => this.show_toast(&format!("流程导出失败：{error}"), true, cx),
            });
        })
        .detach();
    }

    pub(crate) fn workbench_import_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_unified_import(window, cx);
    }
}

/// State of the pre-run dialog: collect run-time inputs, show the complete
/// preview, then execute. Execution re-plans and re-checks conflicts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ResultRowFilter {
    #[default]
    All,
    Failed,
    Succeeded,
}

pub struct RunDialog {
    sample_action: Option<CustomAction>,
    id: String,
    pub flow: Workflow,
    pub files: Vec<PathBuf>,
    include_files: bool,
    pub fields: HashMap<String, Entity<InputState>>,
    plan: Option<RunPlan>,
    retry_plan: Option<RunPlan>,
    report: Option<ExecutionReport>,
    row_limit: usize,
    selecting_tracks: bool,
    track_filter_input: Option<Entity<InputState>>,
    result_filter: ResultRowFilter,
    output_review: Option<run_view::OutputReviewEditor>,
    show_steps: bool,
    show_log: bool,
    pub(super) show_advanced_inputs: bool,
    permission_confirmed: bool,
    open_choice: Option<String>,
    pub busy: bool,
    executing: bool,
    pub(crate) progress: Arc<run_plan::RunProgress>,
    pub error: Option<String>,
}

impl Drop for RunDialog {
    fn drop(&mut self) {
        if self.executing {
            self.progress
                .cancelled
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

fn run_input_value(
    dialog: &RunDialog,
    input: &ActionInput,
    raw: &str,
    revisions: &[CustomAction],
) -> Result<Option<serde_json::Value>> {
    let value = input_validation::field_value(input, raw)?;
    for step in dialog.flow.steps.iter().filter(|step| step.enabled) {
        let Some(action) = resolve_action(step, revisions) else {
            continue;
        };
        for field in &action.inputs {
            if step
                .parameters
                .get(&field.id)
                .and_then(draft::runtime_binding)
                == Some(input.id.as_str())
            {
                input_validation::validate_field(field, value.as_ref())
                    .with_context(|| format!("步骤「{}」的参数「{}」", action.name, field.label))?;
            }
        }
    }
    Ok(value)
}
#[derive(Clone, Debug)]
pub struct PreviewRow {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub error: Option<String>,
    log: Vec<run_plan::RunLogEntry>,
}

impl PreviewRow {
    fn failure(source: PathBuf, error: String) -> Self {
        Self {
            source,
            target: None,
            error: Some(error),
            log: Vec::new(),
        }
    }

    fn from_error(source: PathBuf, error: anyhow::Error) -> Self {
        let entry = run_plan::RunLogEntry::from_error(&source, &error);
        let mut row = Self::failure(source, entry.message.clone());
        row.log.push(entry);
        row
    }

    fn success(source: PathBuf, target: Option<PathBuf>) -> Self {
        Self {
            source,
            target,
            error: None,
            log: Vec::new(),
        }
    }
}

#[derive(Default)]
struct ExecutionReport {
    rows: Vec<PreviewRow>,
    succeeded: usize,
    skipped: usize,
    failed: usize,
    log_error: Option<String>,
    outputs: HashMap<String, serde_json::Value>,
    failed_track_indices: Vec<usize>,
    failed_tracks_text: Vec<String>,
    output_dir: Option<PathBuf>,
}

impl ExecutionReport {
    fn failure(error: anyhow::Error) -> Self {
        if let Some(preflight) = error.downcast_ref::<run_plan::RunPreflightError>() {
            let rows = preflight
                .0
                .iter()
                .cloned()
                .map(|entry| {
                    let mut row = PreviewRow::failure(entry.path.clone(), entry.message.clone());
                    row.log.push(entry);
                    row
                })
                .collect::<Vec<_>>();
            return Self {
                failed: rows.len(),
                rows,
                ..Self::default()
            };
        }
        Self {
            rows: vec![PreviewRow::from_error(PathBuf::new(), error)],
            failed: 1,
            ..Self::default()
        }
    }

    fn log_entries(&self) -> Vec<run_plan::RunLogEntry> {
        self.rows.iter().flat_map(PreviewRow::log_entries).collect()
    }
}

fn workbench_add_action_controls(
    id: &'static str,
    selected_index: Option<usize>,
    _compact: bool,
    cx: &mut Context<crate::MusicDesk>,
) -> Vec<AnyElement> {
    let placements: Vec<(&'static str, &'static str, Option<usize>)> = match selected_index {
        Some(index) => vec![
            ("list-start", "在当前步骤前插入动作", Some(index)),
            ("list-end", "在当前步骤后插入动作", Some(index + 1)),
        ],
        None => vec![("plus", "添加动作到流程", None)],
    };
    placements
        .into_iter()
        .enumerate()
        .map(|(placement_index, (glyph, tip, insert_at))| {
            ui::icon_button((id, placement_index), glyph, tip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.workbench_open_action_picker(insert_at, window, cx);
                }))
                .into_any_element()
        })
        .collect()
}

fn step_from_action(action: &CustomAction) -> WorkflowStep {
    WorkflowStep {
        action_id: action.id.clone(),
        action_version: action.version.clone(),
        parameters: action
            .inputs
            .iter()
            .filter_map(|input| action_input_default(input).map(|value| (input.id.clone(), value)))
            .collect(),
        ..Default::default()
    }
}

fn supports_output_review(action: &CustomAction) -> bool {
    matches!(action.implementation, ActionImplementation::Script { .. })
        && !matches!(
            action.target,
            ActionTarget::AudioFile | ActionTarget::MusicLibrary
        )
        && !action.outputs.is_empty()
}

/// Numbered block header used by the action designer.
fn revision_label(step: &WorkflowStep, revisions: &[CustomAction]) -> String {
    resolve_action(step, revisions)
        .map(|action| action.name.clone())
        .unwrap_or_else(|| format!("缺少动作 {} · {}", step.action_id, step.action_version))
}

fn nonempty_input(value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.trim().to_string())
}

fn validation_field(control: impl IntoElement, error: Option<String>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .w_full()
                .min_w_0()
                .when(error.is_some(), |frame| {
                    frame
                        .border_1()
                        .border_color(ui::tokens::danger())
                        .rounded(px(ui::metrics::RADIUS_CONTROL))
                })
                .child(control),
        )
        .when_some(error, |field, message| {
            field.child(
                div()
                    .text_size(px(11.))
                    .text_color(ui::tokens::danger())
                    .whitespace_normal()
                    .child(message),
            )
        })
}

pub(crate) fn is_advanced_input(input: &ActionInput) -> bool {
    input.advanced
        && (!input.required
            || input
                .default_value
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()))
}

pub(crate) fn default_json_value(input: &ActionInput) -> serde_json::Value {
    action_input_default(input).unwrap_or_default()
}

pub(crate) fn value_differs_from_default(
    input: &ActionInput,
    current: Option<&serde_json::Value>,
) -> bool {
    let Some(current) = current else {
        return false;
    };
    let default = default_json_value(input);
    let is_empty = |value: &serde_json::Value| {
        value.is_null()
            || value.as_str().is_some_and(|text| text.trim().is_empty())
            || (matches!(input.kind, InputKind::MultiChoice | InputKind::Arguments)
                && value.as_array().is_some_and(Vec::is_empty))
    };
    if is_empty(current) || is_empty(&default) {
        return is_empty(current) != is_empty(&default);
    }
    if input.kind == InputKind::Number
        && let (Some(current), Some(default)) = (current.as_number(), default.as_number())
    {
        return !input_validation::compare_numbers(current, default).is_eq();
    }
    if input.kind == InputKind::MultiChoice
        && let (Some(current), Some(default)) = (current.as_array(), default.as_array())
    {
        return current.iter().any(|choice| !default.contains(choice))
            || default.iter().any(|choice| !current.contains(choice));
    }
    current != &default
}

fn action_input_default(input: &ActionInput) -> Option<serde_json::Value> {
    let Some(value) = input.default_value.as_ref() else {
        return match input.kind {
            InputKind::Boolean => Some(serde_json::Value::Bool(false)),
            InputKind::Choice => input
                .choices
                .first()
                .map(|first| choice_options::choice_value(first).to_owned())
                .map(serde_json::Value::String),
            _ => None,
        };
    };
    match input.kind {
        InputKind::Text
        | InputKind::File
        | InputKind::Folder
        | InputKind::Url
        | InputKind::Json => Some(serde_json::Value::String(value.clone())),
        InputKind::Arguments => configured_field_value(input, value).ok().flatten(),
        InputKind::TrackList | InputKind::AudioFileList => {
            serde_json::from_str::<serde_json::Value>(value).ok()
        }
        InputKind::Number => configured_field_value(input, value).ok().flatten(),
        InputKind::Boolean => value.parse::<bool>().ok().map(serde_json::Value::Bool),
        InputKind::Choice => choice_options::has_choice_value(&input.choices, value)
            .then(|| serde_json::Value::String(value.clone())),
        InputKind::MultiChoice => value
            .split('|')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| {
                choice_options::has_choice_value(&input.choices, v)
                    .then(|| serde_json::Value::String(v.to_owned()))
            })
            .collect::<Option<Vec<_>>>()
            .map(serde_json::Value::Array),
    }
}

fn selected_choices(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|_| {
        raw.split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

fn configured_field_value(input: &ActionInput, raw: &str) -> Result<Option<serde_json::Value>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let value = match input.kind {
        InputKind::Number => raw
            .trim()
            .parse::<serde_json::Number>()
            .with_context(|| format!("{} 应为有限数字", input.label))?
            .into(),
        InputKind::Arguments if raw.trim_start().starts_with('[') => {
            serde_json::from_str::<Vec<String>>(raw)
                .context("参数数组必须是 JSON 字符串数组")?
                .into()
        }
        InputKind::Boolean => serde_json::Value::Bool(
            raw.parse::<bool>()
                .with_context(|| format!("{} 应为布尔值", input.label))?,
        ),
        InputKind::MultiChoice => serde_json::json!(selected_choices(raw)),
        _ => serde_json::Value::String(raw.to_owned()),
    };
    Ok(Some(value))
}

fn step_insertion_index(step_count: usize, insert_at: Option<usize>) -> usize {
    insert_at.unwrap_or(step_count).min(step_count)
}

fn format_workbench_size(bytes: u64) -> String {
    const KIB: f64 = 1024.;
    let value = bytes as f64;
    if value >= KIB * KIB {
        format!("{:.1} MiB", value / (KIB * KIB))
    } else if value >= KIB {
        format!("{:.0} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn reorder_item<T>(items: &mut Vec<T>, from: usize, target: usize) -> bool {
    if from >= items.len() || target >= items.len() || from == target {
        return false;
    }
    let item = items.remove(from);
    items.insert(target, item);
    true
}

fn step_parameter_help(step: &WorkflowStep, actions: &[CustomAction]) -> String {
    if let Some(action) = resolve_action(step, actions) {
        let schema = action
            .inputs
            .iter()
            .map(|input| {
                format!(
                    "{}:{}{}{}",
                    input.label,
                    input_kind_label(input.kind),
                    if input.required { "（必填）" } else { "" },
                    input
                        .placeholder
                        .as_deref()
                        .map(|hint| format!("（提示：{hint}）"))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("；");
        return if schema.is_empty() {
            "此动作没有输入参数".into()
        } else {
            format!("流程参数已按动作定义生成：{schema}")
        };
    }
    "此步骤引用的动作修订尚未安装".into()
}

fn workflow_action_inputs(step: &WorkflowStep, actions: &[CustomAction]) -> Vec<ActionInput> {
    resolve_action(step, actions)
        .map(|action| action.inputs.clone())
        .unwrap_or_default()
}

fn value_to_input_text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| value.to_string())
}

fn input_kind_label(kind: InputKind) -> &'static str {
    match kind.canonical() {
        InputKind::Text => "文字",
        InputKind::Number => "数字",
        InputKind::Boolean => "布尔值",
        InputKind::File => "文件",
        InputKind::Folder => "目录",
        InputKind::Choice => "单选",
        InputKind::MultiChoice => "多选",
        InputKind::Json => "JSON 对象",
        InputKind::Arguments => "命令参数",
        InputKind::Url | InputKind::TrackList | InputKind::AudioFileList => unreachable!(),
    }
}

pub(super) fn preview_workflow(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Vec<PreviewRow> {
    RunPlan::prepare(files, flow, actions, flow_inputs).rows
}

#[cfg(test)]
fn build_plan(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<run_plan::PlannedFile>> {
    let plan = RunPlan::prepare(files, flow, actions, flow_inputs);
    plan.check_errors()?;
    Ok(plan.files)
}

pub(crate) fn rename_target(
    source: &Path,
    step: &WorkflowStep,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> Result<(PathBuf, bool)> {
    let pattern = step
        .parameters
        .get("pattern")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if pattern.trim().is_empty() {
        bail!("重命名模板不能为空");
    }
    let name = expand_template(source, pattern, metadata, duration_seconds, size_bytes)?;
    let name = name.trim().to_string();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
    {
        bail!("模板产生了无效文件名：{name}");
    }
    let name = name.trim_end_matches('.').trim_end_matches(' ');
    if name.is_empty() {
        bail!("模板产生了空文件名");
    }
    Ok((source.with_file_name(name), true))
}

pub(crate) fn directory_target(
    source: &Path,
    step: &WorkflowStep,
    move_source: bool,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> Result<(PathBuf, bool)> {
    let destination = step
        .parameters
        .get("destination")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    if destination.is_empty() {
        bail!("目标目录不能为空");
    }
    let target_dir = PathBuf::from(expand_template(
        source,
        destination,
        metadata,
        duration_seconds,
        size_bytes,
    )?);
    if !target_dir.is_absolute() {
        bail!("目标路径必须是绝对路径：{}", target_dir.display());
    }
    if target_dir
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        bail!("目标路径不能包含 ..：{}", target_dir.display());
    }
    if target_dir.exists() && !target_dir.is_dir() {
        bail!("目标路径不是文件夹：{}", target_dir.display());
    }
    let name = source.file_name().context("源文件名无效")?;
    Ok((target_dir.join(name), move_source))
}

fn track_context(source: &Path) -> (crate::library::TrackMetadata, u64, u64) {
    let size_bytes = fs::metadata(source)
        .map(|metadata| metadata.len())
        .unwrap_or_default();
    let (metadata, duration_seconds) = crate::library::read_track(source)
        .map(|track| (track.metadata, track.duration_seconds))
        .unwrap_or_default();
    (metadata, duration_seconds, size_bytes)
}

fn expand_template(
    source: &Path,
    template: &str,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> Result<String> {
    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let extension = source
        .extension()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let title = if metadata.title.trim().is_empty() {
        stem
    } else {
        metadata.title.trim()
    };
    let duration_bucket = match duration_seconds {
        0 => "未知",
        1..=179 => "短于3分钟",
        180..=479 => "3到8分钟",
        _ => "8分钟及以上",
    };
    let size_bucket = match size_bytes {
        0..=10_485_759 => "小于10MB",
        10_485_760..=52_428_799 => "10到50MB",
        52_428_800..=209_715_199 => "50到200MB",
        _ => "200MB及以上",
    };
    let fields = [
        ("title", title.to_string()),
        ("artist", metadata.artist.clone()),
        ("album", metadata.album.clone()),
        (
            "album_artist",
            if metadata.album_artist.trim().is_empty() {
                metadata.artist.clone()
            } else {
                metadata.album_artist.clone()
            },
        ),
        ("genre", metadata.genre.clone()),
        ("year", metadata.year.clone()),
        ("track", metadata.track_number.clone()),
        ("filename", file_name.to_string()),
        ("ext", extension.to_string()),
        ("format", extension.to_ascii_lowercase()),
        ("size_bytes", size_bytes.to_string()),
        ("size_mb", (size_bytes / 1_048_576).to_string()),
        ("size_bucket", size_bucket.to_string()),
        ("duration_seconds", duration_seconds.to_string()),
        ("duration_bucket", duration_bucket.to_string()),
    ];
    let values = fields
        .into_iter()
        .map(|(key, value)| (key, sanitize_template_value(&value)))
        .collect::<HashMap<_, _>>();
    let mut expanded = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        expanded.push_str(&rest[..start]);
        let after_open = &rest[start + 1..];
        let Some(end) = after_open.find('}') else {
            bail!("模板字段缺少右花括号：{rest}");
        };
        let field = &after_open[..end];
        let Some(value) = values.get(field) else {
            bail!("模板字段不支持：{{{field}}}");
        };
        expanded.push_str(value);
        rest = &after_open[end + 1..];
    }
    if rest.contains('}') {
        bail!("模板字段缺少左花括号：{rest}");
    }
    expanded.push_str(rest);
    Ok(expanded)
}

fn sanitize_template_value(value: &str) -> String {
    let cleaned = value
        .chars()
        .map(|ch| {
            if ch.is_control() || ['/', '\\', ':', '*', '?', '"', '<', '>', '|'].contains(&ch) {
                '-'
            } else {
                ch
            }
        })
        .collect::<String>();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'1'..=b'9']))
        });
    if reserved {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

fn path_key(path: &Path) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value
    }
}

#[cfg(test)]
fn execute_workflow(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<ExecutionReport> {
    RunPlan::prepare(files, flow, actions, flow_inputs).execute(flow)
}

/// Appends one JSON line per run so batch history survives restarts.
fn append_run_log(
    path: &Path,
    flow: &Workflow,
    stats: [usize; 3],
    entries: &[run_plan::RunLogEntry],
) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let [succeeded, skipped, failed] = stats;
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let steps_meta: Vec<serde_json::Value> = flow
        .steps
        .iter()
        .filter(|s| s.enabled)
        .map(|s| {
            serde_json::json!({
                "id": s.id,
                "action_id": s.action_id,
                "action_version": s.action_version,
                "parallelism": s.parallelism,
            })
        })
        .collect();
    let line = serde_json::json!({
        "run_id": new_id(),
        "timestamp": now_secs,
        "workflow_id": flow.id,
        "workflow_name": flow.name,
        "parallelism": flow.parallelism,
        "steps": steps_meta,
        "files": succeeded + failed + skipped,
        "succeeded": succeeded,
        "skipped": skipped,
        "failed": failed,
        "entries": entries,
    });
    let bytes = format!("{line}\n");
    static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOG_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    use std::io::Write;
    file.write_all(bytes.as_bytes())?;
    Ok(())
}

fn copy_create_new(source: &Path, target: &Path) -> Result<()> {
    use std::io::Write;
    let mut input = fs::File::open(source)?;
    let mut output = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            bail!("目标文件已存在：{}", target.display())
        }
        Err(error) => return Err(error.into()),
    };
    let copied = std::io::copy(&mut input, &mut output).and_then(|_| output.flush());
    if let Err(error) = copied {
        drop(output);
        let _ = fs::remove_file(target);
        return Err(error.into());
    }
    if let Err(error) = output.sync_all() {
        drop(output);
        let _ = fs::remove_file(target);
        return Err(error.into());
    }
    Ok(())
}

fn collect_workspace_files(root: &std::path::Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            if run_plan::is_link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                pending.push(path);
            } else if metadata.is_file() && is_workspace_file(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok((root.to_owned(), files))
}

fn is_workspace_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| {
            crate::domain::supported_audio_path(path)
                || [
                    "lrc", "elrc", "spl", "ttml", "qrc", "krc", "srt", "ass", "txt",
                ]
                .iter()
                .any(|supported| ext.eq_ignore_ascii_case(supported))
        })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkspaceFolder {
    pub path: PathBuf,
    pub monitor: bool,
}

impl Default for WorkspaceFolder {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            monitor: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkflowEdge {
    pub id: String,
    pub from_step_id: String,
    pub from_output: String,
    pub to_step_id: String,
    pub to_input: String,
}

impl Default for WorkflowEdge {
    fn default() -> Self {
        Self {
            id: new_id(),
            from_step_id: String::new(),
            from_output: String::new(),
            to_step_id: String::new(),
            to_input: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub parallelism: usize,
    pub enabled: bool,
    pub steps: Vec<WorkflowStep>,
    #[serde(default)]
    pub edges: Vec<WorkflowEdge>,
    /// File-object flows run on the selected files; a flow that only uses
    /// run-time inputs can turn this off and run with one click.
    #[serde(default = "default_true")]
    pub requires_files: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_files: Option<WorkFilePolicy>,
    /// Values asked for before the run (rendered as a form; `{input:<id>}` in
    /// action templates reads them).
    #[serde(default)]
    pub runtime_inputs: Vec<ActionInput>,
}

fn default_true() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !value
}

pub(super) const BUILTIN_WORKFLOW_TEMPLATES: [&str; 3] = [
    "歌单链接批量下载、匹配与归档",
    "目录音频自动匹配、重命名与归档",
    "筛选缺失标签/封面歌曲并一键补全",
];

fn builtin_workflow_template(index: usize) -> Option<Workflow> {
    use serde_json::json;
    let template_input = |action_id, input_id| {
        builtin_action_definition(action_id)
            .and_then(|action| action.inputs.into_iter().find(|input| input.id == input_id))
            .expect("built-in workflow input must reference a built-in action input")
    };
    match index {
        0 => {
            let s1_id = "parse".to_owned();
            let s2_id = "download".to_owned();
            let s3_id = "match".to_owned();
            Some(Workflow {
                id: new_id(),
                name: BUILTIN_WORKFLOW_TEMPLATES[0].into(),
                version: default_workflow_version(),
                parallelism: 4,
                enabled: true,
                requires_files: false,
                work_files: Some(WorkFilePolicy::None),
                runtime_inputs: vec![
                    ActionInput {
                        id: "playlist_source".into(),
                        label: "歌单链接、路径或曲目文本".into(),
                        kind: InputKind::Text,
                        required: true,
                        advanced: false,
                        default_value: None,
                        placeholder: Some(
                            "粘贴网易云/QQ/酷狗/酷我/Apple Music/Spotify 歌单链接、本地 .txt/.m3u 路径，或直接粘贴多行“歌名 - 歌手”"
                                .into(),
                        ),
                        choices: Vec::new(),
                        validation: None,
                    },
                    ActionInput {
                        id: "output_dir".into(),
                        label: "保存目录".into(),
                        kind: InputKind::Folder,
                        required: true,
                        advanced: false,
                        default_value: None,
                        placeholder: Some("选择歌曲下载保存目录".into()),
                        choices: Vec::new(),
                        validation: None,
                    },
                    template_input("musicdesk.download_tracks", "quality"),
                    ActionInput {
                        default_value: Some("by_playlist".into()),
                        advanced: false,
                        ..template_input("musicdesk.download_tracks", "folder_mode")
                    },
                    ActionInput {
                        default_value: Some("100".into()),
                        ..template_input("musicdesk.parse_playlist", "limit")
                    },
                    template_input("musicdesk.download_tracks", "platform"),
                    template_input("musicdesk.download_tracks", "export_m3u8"),
                ],
                steps: vec![
                    WorkflowStep {
                        id: s1_id.clone(),
                        action_id: "musicdesk.parse_playlist".into(),
                        action_version: "1.0.0".into(),
                        enabled: true,
                        parameters: serde_json::Map::from_iter([
                            ("url".into(), json!({"$input": "playlist_source"})),
                            ("limit".into(), json!({"$input": "limit"})),
                        ]),
                        on_error: ErrorPolicy::Stop,
                        review_output: false,
                        parallelism: None,
                        x: Some(40),
                        y: Some(80),
                    },
                    WorkflowStep {
                        id: s2_id.clone(),
                        action_id: "musicdesk.download_tracks".into(),
                        action_version: "1.0.0".into(),
                        enabled: true,
                        parameters: serde_json::Map::from_iter([
                            (
                                "tracks".into(),
                                json!({"$from": {"step": s1_id, "output": "tracks"}}),
                            ),
                            ("output_dir".into(), json!({"$input": "output_dir"})),
                            ("quality".into(), json!({"$input": "quality"})),
                            ("folder_mode".into(), json!({"$input": "folder_mode"})),
                            ("platform".into(), json!({"$input": "platform"})),
                            ("export_m3u8".into(), json!({"$input": "export_m3u8"})),
                            ("allow_downgrade".into(), json!(true)),
                            ("skip_existing".into(), json!(true)),
                            ("target_size_mb".into(), json!(0)),
                            ("size_tolerance_mb".into(), json!(10)),
                            ("skip_if_out_of_range".into(), json!(false)),
                            ("max_probe_downloads".into(), json!(2)),
                        ]),
                        on_error: ErrorPolicy::Continue,
                        review_output: false,
                        parallelism: Some(4),
                        x: Some(360),
                        y: Some(80),
                    },
                    WorkflowStep {
                        id: s3_id.clone(),
                        action_id: "musicdesk.auto_match".into(),
                        action_version: "1.0.0".into(),
                        enabled: true,
                        parameters: serde_json::Map::from_iter([
                            ("scope".into(), json!("all")),
                            ("overwrite".into(), json!("blank_only")),
                            ("embed_lyrics".into(), json!(true)),
                            ("save_lrc".into(), json!(false)),
                        ]),
                        on_error: ErrorPolicy::Continue,
                        review_output: false,
                        parallelism: Some(6),
                        x: Some(680),
                        y: Some(80),
                    },
                ],
                edges: vec![WorkflowEdge {
                    id: new_id(),
                    from_step_id: s1_id,
                    from_output: "tracks".into(),
                    to_step_id: s2_id,
                    to_input: "tracks".into(),
                }],
            })
        }
        1 => Some(Workflow {
            id: new_id(),
            name: BUILTIN_WORKFLOW_TEMPLATES[1].into(),
            version: default_workflow_version(),
            parallelism: 4,
            enabled: true,
            requires_files: false,
            work_files: Some(WorkFilePolicy::Optional),
            runtime_inputs: vec![
                ActionInput {
                    id: "source_dir".into(),
                    label: "来源目录".into(),
                    kind: InputKind::Folder,
                    required: true,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("选择待整理音频目录".into()),
                    choices: Vec::new(),
                    validation: None,
                },
                ActionInput {
                    id: "archive_dir".into(),
                    label: "归档根目录".into(),
                    kind: InputKind::Folder,
                    required: true,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("按 歌手/专辑 归档的目标根目录".into()),
                    choices: Vec::new(),
                    validation: None,
                },
                template_input("musicdesk.auto_match", "overwrite"),
            ],
            steps: vec![
                WorkflowStep {
                    id: "scan".into(),
                    action_id: DIRECTORY_SNAPSHOT_ACTION.into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([(
                        "directory".into(),
                        json!({"$input": "source_dir"}),
                    )]),
                    on_error: ErrorPolicy::Stop,
                    review_output: false,
                    parallelism: None,
                    x: Some(40),
                    y: Some(80),
                },
                WorkflowStep {
                    id: "match".into(),
                    action_id: "musicdesk.auto_match".into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([
                        ("scope".into(), json!("all")),
                        ("overwrite".into(), json!({"$input": "overwrite"})),
                        ("embed_lyrics".into(), json!(true)),
                        ("save_lrc".into(), json!(false)),
                    ]),
                    on_error: ErrorPolicy::Continue,
                    review_output: false,
                    parallelism: Some(6),
                    x: Some(340),
                    y: Some(80),
                },
                WorkflowStep {
                    id: "rename".into(),
                    action_id: "musicdesk.rename_file".into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([(
                        "pattern".into(),
                        json!("{artist} - {title}.{ext}"),
                    )]),
                    on_error: ErrorPolicy::Stop,
                    review_output: false,
                    parallelism: None,
                    x: Some(640),
                    y: Some(80),
                },
                WorkflowStep {
                    id: "move".into(),
                    action_id: "musicdesk.move_file".into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([(
                        "destination".into(),
                        json!("{input:archive_dir}/{artist}/{album}"),
                    )]),
                    on_error: ErrorPolicy::Stop,
                    review_output: false,
                    parallelism: None,
                    x: Some(940),
                    y: Some(80),
                },
            ],
            edges: Vec::new(),
        }),
        2 => Some(Workflow {
            id: new_id(),
            name: BUILTIN_WORKFLOW_TEMPLATES[2].into(),
            version: default_workflow_version(),
            parallelism: 6,
            enabled: true,
            requires_files: true,
            work_files: Some(WorkFilePolicy::Required),
            runtime_inputs: vec![template_input("musicdesk.auto_match", "overwrite")],
            steps: vec![
                WorkflowStep {
                    id: "filter".into(),
                    action_id: "musicdesk.filter_audio".into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([
                        ("field".into(), json!("missing_tags")),
                        ("operator".into(), json!("empty")),
                    ]),
                    on_error: ErrorPolicy::Stop,
                    review_output: false,
                    parallelism: None,
                    x: Some(40),
                    y: Some(80),
                },
                WorkflowStep {
                    id: "match".into(),
                    action_id: "musicdesk.auto_match".into(),
                    action_version: "1.0.0".into(),
                    enabled: true,
                    parameters: serde_json::Map::from_iter([
                        ("scope".into(), json!("all")),
                        ("overwrite".into(), json!({"$input": "overwrite"})),
                        ("embed_lyrics".into(), json!(true)),
                        ("save_lrc".into(), json!(false)),
                    ]),
                    on_error: ErrorPolicy::Continue,
                    review_output: false,
                    parallelism: Some(6),
                    x: Some(360),
                    y: Some(80),
                },
            ],
            edges: Vec::new(),
        }),
        _ => None,
    }
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "新建流程".into(),
            version: default_workflow_version(),
            parallelism: 4,
            enabled: false,
            steps: Vec::new(),
            edges: Vec::new(),
            requires_files: true,
            work_files: None,
            runtime_inputs: Vec::new(),
        }
    }
}

fn default_workflow_version() -> String {
    "1.0.0".into()
}

impl Workflow {
    fn has_directory_snapshot(&self) -> bool {
        self.steps
            .iter()
            .find(|step| step.enabled)
            .is_some_and(|step| step.action_id == DIRECTORY_SNAPSHOT_ACTION)
    }

    pub(crate) fn work_file_policy(&self) -> WorkFilePolicy {
        self.work_files.unwrap_or(if self.requires_files {
            WorkFilePolicy::Required
        } else {
            WorkFilePolicy::None
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkFilePolicy {
    None,
    Optional,
    Required,
}

impl WorkFilePolicy {
    const ALL: [Self; 3] = [Self::None, Self::Optional, Self::Required];

    fn label(self) -> &'static str {
        match self {
            Self::None => "无需工作文件",
            Self::Optional => "工作文件可选",
            Self::Required => "需要工作文件",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkflowStep {
    pub id: String,
    pub action_id: String,
    /// Empty for workflows imported from v1 before action version pinning.
    pub action_version: String,
    pub enabled: bool,
    pub parameters: serde_json::Map<String, serde_json::Value>,
    pub on_error: ErrorPolicy,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_output: bool,
    /// Optional per-step concurrency override (1..=64); `None` inherits `Workflow::parallelism`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallelism: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
}

impl Default for WorkflowStep {
    fn default() -> Self {
        Self {
            id: new_id(),
            action_id: String::new(),
            action_version: String::new(),
            enabled: true,
            parameters: serde_json::Map::new(),
            on_error: ErrorPolicy::Stop,
            review_output: false,
            parallelism: None,
            x: None,
            y: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorPolicy {
    #[default]
    Stop,
    Continue,
}

fn action_manifest_template() -> CustomAction {
    CustomAction {
        id: "example.my_action".into(),
        name: "新动作".into(),
        version: "1.0.0".into(),
        description: String::new(),
        group: String::new(),
        target: ActionTarget::AudioFile,
        license: "MIT".into(),
        category: ActionCategory::ObjectAction,
        inputs: Vec::new(),
        outputs: Vec::new(),
        output_labels: BTreeMap::new(),
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::SerializeByResource,
        idempotent: false,
        error_policy: ErrorPolicy::Stop,
        permissions: Vec::new(),
        required_capabilities: None,
        implementation_hash: String::new(),
        code: String::new(),
        implementation: ActionImplementation::Unsupported,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default)]
    pub target: ActionTarget,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub category: ActionCategory,
    pub inputs: Vec<ActionInput>,
    #[serde(default)]
    pub outputs: Vec<ActionOutput>,
    #[serde(default)]
    pub output_labels: BTreeMap<String, String>,
    #[serde(default)]
    pub resource_scope: ResourceScope,
    #[serde(default)]
    pub concurrency_policy: ConcurrencyPolicy,
    #[serde(default)]
    pub idempotent: bool,
    #[serde(default)]
    pub error_policy: ErrorPolicy,
    #[serde(default)]
    pub permissions: Vec<ActionPermission>,
    /// SHA-256 of the implementation source. Empty is accepted only for v1 compatibility.
    #[serde(default)]
    pub implementation_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_capabilities: Option<Vec<String>>,
    /// Legacy script source from v1; kept only so old files still parse. It is
    /// never executed: an action without a declarative implementation is
    /// blocked in preview/execution instead.
    #[serde(default)]
    pub code: String,
    /// What the executor actually runs. A built-in action pins its own
    /// implementation; a custom action stores the template it was defined with,
    /// so editing it changes both the parameter form and the behavior.
    #[serde(default)]
    pub implementation: ActionImplementation,
}

/// Declarative implementation of an action step.
///
/// Only the variants below map to an executor. `Unsupported` exists so v1
/// script actions stay visible in the library (marked as not executable) rather
/// than silently pretending they work.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionImplementation {
    #[default]
    Unsupported,
    Rename {
        /// File-name template; may reference `{param:<id>}` / `{input:<id>}`
        /// plus the metadata variables understood by `expand_template`.
        pattern: String,
    },
    Move {
        destination: String,
    },
    Copy {
        destination: String,
    },
    DirectorySnapshot,
    ParsePlaylist,
    DownloadTracks,
    AutoMatch,
    FilterAudio,
    RunProgram,
    PowerOperation,
    /// A sandboxed script returning a per-file instruction. The host performs
    /// the file operation after preview/conflict checks.
    Script {
        source: String,
    },
}

/// Starting point for a scripted action: three labeled blocks the designer
/// fills in (read parameters, compute target, return an instruction).
pub(crate) fn script_template() -> String {
    r#"// ① 读取参数：input 是本步骤表单值（已按动作定义校验），item 是当前文件与标签

// ② 计算目标：可用 item.stem / item.title / item.artist / item.extension / item.path

// ③ 返回指令：
//   { kind: "rename", name: "新文件名.ext" }
//   { kind: "copy", destination: "D:/绝对目录" }
//   { kind: "move", destination: "D:/绝对目录" }
//   { kind: "skip" }
return { kind: "skip" };
"#
    .to_string()
}
/// Editor-facing choice of implementation kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub(crate) enum ImplementationKind {
    Rename,
    Move,
    Copy,
    ParsePlaylist,
    DownloadTracks,
    AutoMatch,
    FilterAudio,
    RunProgram,
    PowerOperation,
    Script,
}

impl ImplementationKind {
    pub(crate) fn from_implementation(implementation: &ActionImplementation) -> (Self, String) {
        match implementation {
            ActionImplementation::Rename { pattern } => (Self::Rename, pattern.clone()),
            ActionImplementation::Move { destination } => (Self::Move, destination.clone()),
            ActionImplementation::Copy { destination } => (Self::Copy, destination.clone()),
            ActionImplementation::ParsePlaylist => (Self::ParsePlaylist, String::new()),
            ActionImplementation::DownloadTracks => (Self::DownloadTracks, String::new()),
            ActionImplementation::AutoMatch => (Self::AutoMatch, String::new()),
            ActionImplementation::FilterAudio => (Self::FilterAudio, String::new()),
            ActionImplementation::RunProgram => (Self::RunProgram, String::new()),
            ActionImplementation::PowerOperation => (Self::PowerOperation, String::new()),
            ActionImplementation::Script { source } => (Self::Script, source.clone()),
            ActionImplementation::Unsupported | ActionImplementation::DirectorySnapshot => {
                (Self::Rename, String::new())
            }
        }
    }

    pub(crate) fn build(self, template: String) -> ActionImplementation {
        match self {
            Self::Rename => ActionImplementation::Rename { pattern: template },
            Self::Move => ActionImplementation::Move {
                destination: template,
            },
            Self::Copy => ActionImplementation::Copy {
                destination: template,
            },
            Self::ParsePlaylist => ActionImplementation::ParsePlaylist,
            Self::DownloadTracks => ActionImplementation::DownloadTracks,
            Self::AutoMatch => ActionImplementation::AutoMatch,
            Self::FilterAudio => ActionImplementation::FilterAudio,
            Self::RunProgram => ActionImplementation::RunProgram,
            Self::PowerOperation => ActionImplementation::PowerOperation,
            Self::Script => ActionImplementation::Script { source: template },
        }
    }
}
impl ActionImplementation {
    #[allow(dead_code)]
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Unsupported => "未接入执行器",
            Self::Rename { .. } => "重命名",
            Self::Move { .. } => "移动",
            Self::Copy { .. } => "复制",
            Self::DirectorySnapshot => "目录快照",
            Self::ParsePlaylist => "歌单解析",
            Self::DownloadTracks => "批量下载",
            Self::AutoMatch => "自动匹配",
            Self::FilterAudio => "条件过滤",
            Self::RunProgram => "运行外部程序",
            Self::PowerOperation => "系统电源操作",
            Self::Script { .. } => "脚本",
        }
    }
    #[allow(dead_code)]
    pub(crate) fn description(&self) -> String {
        match self {
            Self::Unsupported => "该动作没有可执行实现，不能加入生产流程。".into(),
            Self::Rename { pattern } => format!("按模板生成文件名：{pattern}"),
            Self::Move { destination } | Self::Copy { destination } => {
                format!("按模板生成目标目录：{destination}")
            }
            Self::DirectorySnapshot => "在预览时扫描目录并捕获音频文件清单。".into(),
            Self::ParsePlaylist => "解析网易云/QQ音乐歌单链接或本地 M3U，产出曲目列表。".into(),
            Self::DownloadTracks => "按音质和目录设置批量下载上游曲目并输出本地路径。".into(),
            Self::AutoMatch => "按覆盖策略自动匹配标签、歌词与封面。".into(),
            Self::FilterAudio => "按标签、格式或时长条件过滤音频对象。".into(),
            Self::RunProgram => "使用审查后的路径和参数启动外部程序。".into(),
            Self::PowerOperation => "在明确授权后安排 Windows 电源操作。".into(),
            Self::Script { source } => {
                format!("脚本返回每文件指令（{} 字符）", source.chars().count())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionTarget {
    #[default]
    AudioFile,
    Playlist,
    Workflow,
    MusicLibrary,
    System,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionCategory {
    Trigger,
    Filter,
    #[default]
    ObjectAction,
    GlobalAction,
    Verify,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResourceScope {
    #[default]
    PerFile,
    PathPrefix,
    Global,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConcurrencyPolicy {
    #[default]
    ParallelSafe,
    SerializeByResource,
    AskOnOverlap,
    Exclusive,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionOutput {
    pub id: String,
    pub kind: InputKind,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ActionPermission {
    MetadataRead,
    MetadataWrite,
    FileRead,
    FileWrite,
    Network,
    ExternalProgram,
    SystemControl,
}

impl ActionPermission {
    fn label(self) -> &'static str {
        match self {
            Self::MetadataRead => "读取元数据",
            Self::MetadataWrite => "写入元数据",
            Self::FileRead => "读取文件",
            Self::FileWrite => "写入文件",
            Self::Network => "网络访问",
            Self::ExternalProgram => "运行外部程序",
            Self::SystemControl => "系统控制",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionInput {
    pub id: String,
    pub label: String,
    pub kind: InputKind,
    pub required: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub advanced: bool,
    pub default_value: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<input_validation::InputValidation>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    Text,
    Number,
    Boolean,
    File,
    Folder,
    Choice,
    /// Several values from `choices`; stored as a JSON array of strings.
    MultiChoice,
    /// Legacy alias kept only for deserializing older serialized workflows/actions.
    Url,
    /// Legacy alias kept only for deserializing older serialized workflows/actions.
    TrackList,
    /// Legacy alias kept only for deserializing older serialized workflows/actions.
    AudioFileList,
    Json,
    Arguments,
}

impl InputKind {
    pub(crate) fn canonical(self) -> Self {
        match self {
            Self::Url => Self::Text,
            Self::TrackList | Self::AudioFileList => Self::Json,
            other => other,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowBundle {
    pub format_version: u32,
    pub workflows: Vec<Workflow>,
    /// Only custom actions referenced by bundled workflows are included.
    pub custom_actions: Vec<CustomAction>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionPackageManifest {
    pub format_version: u32,
    pub entry: String,
    pub action: CustomAction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ActionWorkerRequest {
    code: String,
    #[serde(default)]
    item: serde_json::Value,
    #[serde(default)]
    items: Vec<serde_json::Value>,
    input: serde_json::Value,
    #[serde(default = "default_true")]
    dry_run: bool,
    #[serde(default)]
    syntax_only: bool,
    #[serde(default)]
    policy: host_api::Policy,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ActionWorkerResponse {
    value: Option<serde_json::Value>,
    #[serde(default)]
    values: Vec<serde_json::Value>,
    logs: Vec<String>,
    #[serde(default)]
    effects: Vec<host_api::Effect>,
    error: Option<String>,
}

pub fn action_worker_main() -> Result<()> {
    use std::io::{Read, Write};
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 8 * 1024 * 1024 {
        bail!("动作请求超过8 MiB");
    }
    let request: ActionWorkerRequest = serde_json::from_slice(&bytes)?;
    let result = if request.syntax_only {
        check_action_syntax(&request.code).map(|()| ActionWorkerResponse::default())
    } else {
        let items = if request.items.is_empty() {
            std::slice::from_ref(&request.item)
        } else {
            &request.items
        };
        evaluate_js_request(
            &request.code,
            items,
            &request.input,
            request.dry_run,
            request.policy,
        )
    };
    let response = result.unwrap_or_else(|error| ActionWorkerResponse {
        error: Some(format!("{error:#}")),
        ..Default::default()
    });
    let response_bytes = serde_json::to_vec(&response)?;
    if response_bytes.len() > ACTION_OUTPUT_LIMIT * 8 {
        bail!("动作响应超过2 MiB");
    }
    std::io::stdout().write_all(&response_bytes)?;
    Ok(())
}

fn check_action_syntax(source: &str) -> Result<()> {
    let runtime = rquickjs::Runtime::new()?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| {
        let globals = ctx.globals();
        globals.set("__source", source)?;
        ctx.eval::<(), _>("new Function(__source);")
            .map_err(|error| {
                anyhow::anyhow!(
                    "JavaScript 语法错误：{}",
                    rquickjs::CaughtError::from_error(&ctx, error)
                )
            })
    })
}

#[cfg(debug_assertions)]
pub fn action_sample_probe_main() -> Result<()> {
    use std::io::{Read, Write};
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 2 * 1024 * 1024 {
        bail!("动作探针请求超过2 MiB");
    }
    let request: ActionWorkerRequest = serde_json::from_slice(&bytes)?;
    let action = CustomAction {
        id: "debug.sample".into(),
        name: "debug sample".into(),
        version: "1.0.0".into(),
        description: String::new(),
        group: String::new(),
        target: ActionTarget::AudioFile,
        license: "MIT".into(),
        category: ActionCategory::ObjectAction,
        inputs: Vec::new(),
        outputs: Vec::new(),
        output_labels: BTreeMap::new(),
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::ParallelSafe,
        idempotent: true,
        error_policy: ErrorPolicy::Stop,
        permissions: Vec::new(),
        implementation_hash: String::new(),
        required_capabilities: None,
        code: request.code,
        implementation: ActionImplementation::Unsupported,
    };
    let response = match run_action_sample(&action, request.item, request.input) {
        Ok((value, logs)) => ActionWorkerResponse {
            value: Some(value.clone()),
            values: vec![value],
            logs,
            effects: Vec::new(),
            error: None,
        },
        Err(error) => ActionWorkerResponse {
            value: None,
            values: Vec::new(),
            logs: Vec::new(),
            effects: Vec::new(),
            error: Some(format!("{error:#}")),
        },
    };
    std::io::stdout().write_all(&serde_json::to_vec(&response)?)?;
    Ok(())
}

fn validate_script_abs_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("路径不能为空");
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        bail!("路径必须是绝对路径：{trimmed}");
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!("路径不能包含上级跳转 ..：{trimmed}");
    }
    Ok(path)
}

fn metadata_field_by_key(key: &str) -> Option<crate::library::MetadataField> {
    use crate::library::MetadataField;
    match key {
        "title" => Some(MetadataField::Title),
        "artist" => Some(MetadataField::Artist),
        "album" => Some(MetadataField::Album),
        "lyrics" => Some(MetadataField::Lyrics),
        "album_artist" => Some(MetadataField::AlbumArtist),
        "genre" => Some(MetadataField::Genre),
        "year" => Some(MetadataField::Year),
        "track" | "track_number" => Some(MetadataField::TrackNumber),
        "cover" => Some(MetadataField::Cover),
        other => MetadataField::ALL
            .into_iter()
            .find(|f| f.extra_key() == Some(other)),
    }
}

fn metadata_field_value(
    meta: &crate::library::TrackMetadata,
    field: crate::library::MetadataField,
) -> &str {
    field.value(meta)
}

fn set_metadata_field_value(
    meta: &mut crate::library::TrackMetadata,
    field: crate::library::MetadataField,
    value: String,
) {
    use crate::library::MetadataField;
    if let Some(extra_key) = field.extra_key() {
        if value.trim().is_empty() {
            meta.extra.remove(extra_key);
        } else {
            meta.extra.insert(extra_key.to_owned(), value);
        }
        return;
    }
    match field {
        MetadataField::Title => meta.title = value,
        MetadataField::Artist => meta.artist = value,
        MetadataField::Album => meta.album = value,
        MetadataField::Lyrics => meta.lyrics = value,
        MetadataField::AlbumArtist => meta.album_artist = value,
        MetadataField::Genre => meta.genre = value,
        MetadataField::Year => meta.year = value,
        MetadataField::TrackNumber => meta.track_number = value,
        _ => {}
    }
}

fn script_http_get_bytes(
    url_raw: &str,
    headers: Option<&serde_json::Map<String, serde_json::Value>>,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    use std::io::Read;
    let url = reqwest::Url::parse(url_raw.trim()).context("请求 URL 格式无效")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持无凭据的 HTTP/HTTPS 地址");
    }
    let mut req = crate::http::blocking_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(15))
        .header(reqwest::header::USER_AGENT, run_plan::PLAYLIST_USER_AGENT);
    if let Some(map) = headers {
        for (k, v) in map {
            if let Some(val) = v.as_str() {
                req = req.header(k.as_str(), val);
            }
        }
    }
    let resp = req.send()?;
    if !resp.status().is_success() {
        bail!("HTTP 请求失败：状态码 {}", resp.status().as_u16());
    }
    let mut buf = Vec::new();
    resp.take(max_bytes as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        bail!("响应内容超过 {} 字节限制", max_bytes);
    }
    Ok(buf)
}

fn shared_worker_runtime() -> Result<&'static tokio::runtime::Runtime> {
    static WORKER_RT: std::sync::OnceLock<std::result::Result<tokio::runtime::Runtime, String>> =
        std::sync::OnceLock::new();
    match WORKER_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .map_err(|e| format!("{e:#}"))
    }) {
        Ok(rt) => Ok(rt),
        Err(msg) => bail!("无法初始化工作台异步运行时：{msg}"),
    }
}

fn cached_worker_api_key() -> String {
    static WORKER_KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORKER_KEY
        .get_or_init(|| crate::settings::load_api_key().unwrap_or_default())
        .clone()
}

fn shared_worker_provider() -> Result<crate::provider::ChkszProvider> {
    crate::provider::ChkszProvider::new(cached_worker_api_key())
}

fn song_from_value(value: &serde_json::Value) -> crate::domain::Song {
    let normalize_platform = |p: &str| -> &'static str {
        match p.trim().to_ascii_lowercase().as_str() {
            "qq" | "tx" => "qq",
            "kugou" | "kg" => "kugou",
            _ => "netease",
        }
    };
    let normalize_provider = |p: &str| -> &'static str {
        match p.trim().to_ascii_lowercase().as_str() {
            "lx" => "lx",
            "lyrico" => "lyrico",
            "builtin" => "builtin",
            _ => "chksz",
        }
    };
    if let Some(query) = value.as_str() {
        let mut song = crate::domain::Song {
            provider_id: "chksz",
            platform: "netease",
            source_name: "脚本输入",
            id: String::new(),
            title: query.trim().to_owned(),
            artist: String::new(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        if let Some((artist, title)) = query.split_once(" - ") {
            song.artist = artist.trim().to_owned();
            song.title = title.trim().to_owned();
        }
        return song;
    }
    let platform = normalize_platform(value["platform"].as_str().unwrap_or("netease"));
    let provider_id = normalize_provider(value["provider_id"].as_str().unwrap_or("chksz"));
    crate::domain::Song {
        provider_id,
        platform,
        source_name: match platform {
            "qq" => "QQ 音乐",
            "kugou" => "酷狗音乐",
            _ => "网易云音乐",
        },
        id: value["id"].as_str().unwrap_or_default().to_owned(),
        title: value["title"].as_str().unwrap_or_default().to_owned(),
        artist: value["artist"].as_str().unwrap_or_default().to_owned(),
        album: value["album"].as_str().unwrap_or_default().to_owned(),
        duration_seconds: value["duration_seconds"]
            .as_u64()
            .or_else(|| value["durationSeconds"].as_u64()),
        cover_url: value["cover_url"]
            .as_str()
            .or_else(|| value["coverUrl"].as_str())
            .map(str::to_owned),
    }
}

fn preview_download_path(
    directory: &Path,
    song: &crate::domain::Song,
    quality: &str,
    settings: &crate::settings::AppSettings,
) -> PathBuf {
    directory.join(crate::domain::download_relative_path(
        song,
        "flac",
        quality,
        &settings.download_filename_template,
        settings.download_folder_mode,
    ))
}

#[cfg(test)]
mod download_naming_tests {
    use super::run_plan::PlaylistTrack;
    use crate::settings::{AppSettings, DownloadFolderMode};
    use std::path::Path;

    #[test]
    fn simulated_playlist_download_uses_the_configured_path() {
        let settings = AppSettings {
            download_filename_template: "{title} [{quality}]".into(),
            download_folder_mode: DownloadFolderMode::ByArtistAlbum,
            ..Default::default()
        };
        let track = PlaylistTrack {
            title: "歌曲".into(),
            artist: "歌手".into(),
            album: "专辑".into(),
            ..Default::default()
        };
        assert_eq!(
            track.preview_path(Path::new("music"), "lossless", None, &settings),
            Path::new("music")
                .join("歌手")
                .join("专辑")
                .join("歌曲 [lossless].flac")
        );
    }
}

struct ScriptDownloadOptions {
    platform: Option<String>,
    skip_existing: bool,
    allow_downgrade: bool,
    size_policy: Option<crate::domain::SizeSelectionPolicy>,
    concurrency: Option<usize>,
    filename_template: Option<String>,
    connections: Option<usize>,
}

fn nonempty_string(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn parse_download_connections(value: Option<&serde_json::Value>) -> Result<Option<usize>> {
    value
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str()?.parse().ok())
                .filter(|connections| (1..=16).contains(connections))
                .map(|connections| connections as usize)
                .context("单曲连接数必须为 1 到 16 的整数")
        })
        .transpose()
}

impl ScriptDownloadOptions {
    fn settings(&self, mut settings: crate::settings::AppSettings) -> crate::settings::AppSettings {
        if let Some(template) = &self.filename_template {
            settings.download_filename_template.clone_from(template);
        }
        if let Some(connections) = self.connections {
            settings.download_connections = connections;
        }
        settings
    }
}

fn parse_script_download_options(
    quality_or_opts: &serde_json::Value,
    skip_existing_arg: &serde_json::Value,
) -> Result<(String, ScriptDownloadOptions)> {
    let default_skip = skip_existing_arg.as_bool().unwrap_or(true);
    if let Some(obj) = quality_or_opts.as_object() {
        let quality = obj
            .get("quality")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("lossless")
            .to_owned();
        let platform = obj
            .get("platform")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
            .map(str::to_owned);
        let skip_existing = obj
            .get("skipExisting")
            .or_else(|| obj.get("skip_existing"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(default_skip);
        let allow_downgrade = obj
            .get("allowDowngrade")
            .or_else(|| obj.get("allow_downgrade"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let target_mb = obj
            .get("targetSizeMb")
            .or_else(|| obj.get("target_size_mb"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let size_policy = if target_mb > 0.0 {
            let tol_mb = obj
                .get("sizeToleranceMb")
                .or_else(|| obj.get("size_tolerance_mb"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(10.0)
                .max(1.0);
            let skip_if_out = obj
                .get("skipIfOutOfRange")
                .or_else(|| obj.get("skip_if_out_of_range"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let max_probes = obj
                .get("maxProbeDownloads")
                .or_else(|| obj.get("max_probe_downloads"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(2)
                .clamp(0, 5) as usize;
            let allow_effects = obj
                .get("allowEffects")
                .or_else(|| obj.get("allow_effects"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            Some(crate::domain::SizeSelectionPolicy {
                target_bytes: (target_mb * 1024.0 * 1024.0) as u64,
                tolerance_bytes: (tol_mb * 1024.0 * 1024.0) as u64,
                skip_if_out_of_range: skip_if_out,
                max_probe_downloads: max_probes,
                allow_effects,
            })
        } else {
            None
        };
        let concurrency = obj
            .get("concurrency")
            .and_then(serde_json::Value::as_u64)
            .map(|n| (n as usize).clamp(1, 8));
        Ok((
            quality,
            ScriptDownloadOptions {
                platform,
                skip_existing,
                allow_downgrade,
                size_policy,
                concurrency,
                filename_template: nonempty_string(
                    obj.get("filenameTemplate")
                        .or_else(|| obj.get("filename_template")),
                ),
                connections: parse_download_connections(obj.get("connections"))?,
            },
        ))
    } else {
        let quality = quality_or_opts
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("lossless")
            .to_owned();
        Ok((
            quality,
            ScriptDownloadOptions {
                platform: None,
                skip_existing: default_skip,
                allow_downgrade: true,
                size_policy: None,
                concurrency: None,
                filename_template: None,
                connections: None,
            },
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn download_one_track(
    provider: &crate::provider::ChkszProvider,
    downloader: &crate::download::DownloadManager,
    track: &run_plan::PlaylistTrack,
    direct_song: Option<crate::domain::Song>,
    output_dir: &Path,
    quality: &str,
    platform_filter: Option<&str>,
    skip_existing: bool,
    allow_downgrade: bool,
    size_policy: Option<&crate::domain::SizeSelectionPolicy>,
    cancel: &std::sync::atomic::AtomicBool,
) -> crate::domain::DownloadOutcome {
    let (title, artist, album) = (
        track.title.as_str(),
        track.artist.as_str(),
        track.album.as_str(),
    );
    let candidates: Vec<crate::domain::Song> = if let Some(song) = direct_song {
        vec![song]
    } else {
        let query = format!("{title} {artist}").trim().to_owned();
        let platform_hint = platform_filter.map(str::to_ascii_lowercase);
        let enabled = match platform_hint.as_deref() {
            Some("netease") => [true, false, false],
            Some("qq") => [false, true, false],
            Some("kugou") => [false, false, true],
            _ => [true, true, true],
        };
        match provider.search_enabled(&query, enabled).await {
            Ok((songs, _)) => {
                let unhealthy_keys: HashSet<String> = crate::plugins::unhealthy_plugins(2)
                    .into_iter()
                    .map(|h| h.health_key)
                    .collect();
                let score = |s: &crate::domain::Song| -> f64 {
                    let src_key = crate::plugins::song_source_key(s);
                    let unhealthy_penalty = if unhealthy_keys.contains(&src_key)
                        || src_key
                            .split_once(':')
                            .is_some_and(|(pid, _)| unhealthy_keys.contains(pid))
                    {
                        -0.6
                    } else {
                        0.0
                    };
                    if track
                        .platform
                        .as_deref()
                        .is_some_and(|platform| s.platform.eq_ignore_ascii_case(platform))
                        && track.id.as_deref().is_some_and(|id| {
                            s.id == id
                                || serde_json::from_str::<serde_json::Value>(&s.id)
                                    .ok()
                                    .is_some_and(|payload| {
                                        ["id", "songid", "songmid", "mid"].iter().any(|key| {
                                            payload.get(key).is_some_and(|value| {
                                                value.as_str().is_some_and(|value| value == id)
                                                    || value.as_u64().is_some_and(|value| {
                                                        value.to_string() == id
                                                    })
                                            })
                                        })
                                    })
                        })
                    {
                        return 2.0 + unhealthy_penalty;
                    }
                    let mut sc = crate::matching::similarity(title, &s.title) * 0.6;
                    if !artist.is_empty() {
                        sc += crate::matching::similarity(artist, &s.artist) * 0.25;
                    }
                    if !album.is_empty() {
                        sc += crate::matching::similarity(album, &s.album) * 0.1;
                    }
                    if let Some((expected, actual)) = track.duration_seconds.zip(s.duration_seconds)
                    {
                        sc += if expected.abs_diff(actual) <= 3 {
                            0.05
                        } else if expected.abs_diff(actual) > 15 {
                            -0.2
                        } else {
                            0.0
                        };
                    }
                    sc + unhealthy_penalty
                };
                let mut scored: Vec<(f64, crate::domain::Song)> = songs
                    .into_iter()
                    .filter(|s| {
                        platform_filter.is_none_or(|filter| {
                            s.platform.eq_ignore_ascii_case(filter)
                                || crate::plugins::song_source_key(s).eq_ignore_ascii_case(filter)
                                || crate::plugins::song_source_key(s)
                                    .split_once(':')
                                    .is_some_and(|(plugin, _)| plugin.eq_ignore_ascii_case(filter))
                        })
                    })
                    .map(|s| (score(&s), s))
                    .collect();
                scored.sort_by(|a, b| b.0.total_cmp(&a.0));
                // Pick up to 5 strong candidates, preferring distinct sources first so a failing
                // platform/sub-source automatically falls back to another working source.
                let mut ranked: Vec<crate::domain::Song> = Vec::new();
                let mut seen_sources: HashSet<String> = HashSet::new();
                let mut overflow: Vec<crate::domain::Song> = Vec::new();
                for (sc, s) in scored {
                    if !ranked.is_empty() && sc < 0.45 {
                        continue;
                    }
                    let src_key = crate::plugins::song_source_key(&s);
                    if seen_sources.insert(src_key) {
                        ranked.push(s);
                        if ranked.len() >= 5 {
                            break;
                        }
                    } else if overflow.len() < 3 {
                        overflow.push(s);
                    }
                }
                for extra in overflow {
                    if ranked.len() >= 5 {
                        break;
                    }
                    ranked.push(extra);
                }
                if ranked.is_empty() {
                    return crate::domain::DownloadOutcome {
                        ok: false,
                        status: crate::domain::DownloadStatus::Failed,
                        error_code: Some(crate::domain::DownloadErrorCode::NoSearchResult),
                        error: Some(format!("未搜索到匹配曲目：{query}")),
                        path: None,
                        platform: platform_filter.unwrap_or_default().to_owned(),
                        provider_id: String::new(),
                        song_id: String::new(),
                        title: title.to_owned(),
                        artist: artist.to_owned(),
                        album: album.to_owned(),
                        requested_quality: quality.to_owned(),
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
                        skipped: false,
                        candidates_checked: Vec::new(),
                    };
                }
                ranked
            }
            Err(err) => {
                return crate::domain::DownloadOutcome {
                    ok: false,
                    status: crate::domain::DownloadStatus::Failed,
                    error_code: Some(crate::domain::DownloadErrorCode::NetworkError),
                    error: Some(format!("搜索曲目失败：{err:#}")),
                    path: None,
                    platform: platform_filter.unwrap_or_default().to_owned(),
                    provider_id: String::new(),
                    song_id: String::new(),
                    title: title.to_owned(),
                    artist: artist.to_owned(),
                    album: album.to_owned(),
                    requested_quality: quality.to_owned(),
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
                    skipped: false,
                    candidates_checked: Vec::new(),
                };
            }
        }
    };

    let mut all_checked = Vec::new();
    let mut last_outcome: Option<crate::domain::DownloadOutcome> = None;
    for song in &candidates {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let mut outcome = downloader
            .download_with_policy(
                provider,
                song,
                output_dir,
                quality,
                skip_existing,
                allow_downgrade,
                size_policy,
                cancel,
            )
            .await;
        all_checked.extend(outcome.candidates_checked.iter().cloned());
        if outcome.ok
            || outcome.skipped
            || outcome.error_code == Some(crate::domain::DownloadErrorCode::Cancelled)
        {
            outcome.candidates_checked = all_checked;
            return outcome;
        }
        last_outcome = Some(outcome);
    }
    let mut final_outcome = last_outcome.unwrap_or_else(|| crate::domain::DownloadOutcome {
        ok: false,
        status: crate::domain::DownloadStatus::Failed,
        error_code: Some(crate::domain::DownloadErrorCode::Cancelled),
        error: Some("已取消".into()),
        path: None,
        platform: platform_filter.unwrap_or_default().to_owned(),
        provider_id: String::new(),
        song_id: String::new(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        album: album.to_owned(),
        requested_quality: quality.to_owned(),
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
        skipped: false,
        candidates_checked: Vec::new(),
    });
    final_outcome.candidates_checked = all_checked;
    final_outcome
}

fn auto_match_report_json(
    path: &Path,
    report: &crate::matching::AutoMatchDetailedReport,
) -> serde_json::Value {
    serde_json::json!({
        "ok": report.ok,
        "dryRun": false,
        "path": path.to_string_lossy(),
        "effective_scope": report.effective_scope,
        "overwrite": report.overwrite,
        "embed_lyrics": report.embed_lyrics,
        "save_lrc": report.save_lrc,
        "matched_source": report.matched_source,
        "matched_title": report.matched_title,
        "matched_artist": report.matched_artist,
        "matched_score": report.matched_score,
        "tags": {
            "status": report.tags_status,
            "written_fields": report.tags_written_fields,
            "skipped_fields": report.tags_skipped_fields,
            "reason": report.tags_reason,
        },
        "lyrics": {
            "status": report.lyrics_status,
            "embedded": report.lyrics_embedded,
            "sidecar_path": report.lyrics_sidecar_path,
            "reason": report.lyrics_reason,
        },
        "cover": {
            "status": report.cover_status,
            "bytes": report.cover_bytes,
            "reason": report.cover_reason,
        },
        "message": report.message,
    })
}

fn workbench_host_call(op: &str, arg_json: &str, dry_run: bool) -> Result<serde_json::Value> {
    let args: serde_json::Value = serde_json::from_str(arg_json).unwrap_or(serde_json::Value::Null);
    match op {
        "playlist.parse" => {
            let url = args["url"].as_str().unwrap_or_default();
            let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 500) as usize;
            let tracks = run_plan::parse_playlist_items(url, limit)?;
            Ok(serde_json::to_value(tracks)?)
        }
        "playlist.parseText" => {
            let text = args["text"].as_str().unwrap_or_default();
            let limit = args["limit"].as_u64().unwrap_or(500).clamp(1, 2000) as usize;
            let tracks = run_plan::parse_playlist_text(text, limit);
            Ok(serde_json::to_value(tracks)?)
        }
        "playlist.writeM3u" => {
            let out_path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let files = args["files"].as_array().context("files 必须是路径数组")?;
            let overwrite = args["overwrite"].as_bool().unwrap_or(false);
            if !overwrite && out_path.exists() {
                bail!("目标 M3U 文件已存在：{}", out_path.display());
            }
            let mut lines = vec!["#EXTM3U".to_owned()];
            for entry in files {
                if let Some(p) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    lines.push(p.to_owned());
                }
            }
            let content = format!("{}\n", lines.join("\n"));
            if !dry_run {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&out_path, &content)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "path": out_path.to_string_lossy(),
                "count": lines.len().saturating_sub(1),
                "dryRun": dry_run,
            }))
        }
        "library.readTags" => {
            let path = Path::new(args["path"].as_str().unwrap_or_default());
            let (meta, duration_seconds, size_bytes) = track_context(path);
            let writable = fs::metadata(path).is_ok_and(|m| !m.permissions().readonly());
            Ok(serde_json::json!({
                "title": meta.title,
                "artist": meta.artist,
                "album": meta.album,
                "album_artist": meta.album_artist,
                "genre": meta.genre,
                "year": meta.year,
                "track_number": meta.track_number,
                "lyrics": meta.lyrics,
                "has_cover": meta.has_cover,
                "writable": writable,
                "extra": meta.extra,
                "duration_seconds": duration_seconds,
                "size_bytes": size_bytes,
            }))
        }
        "library.writeTags" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let fields_obj = args["fields"].as_object().context("fields 必须是对象")?;
            let overwrite_all = args["overwrite"].as_str() == Some("overwrite_all");
            let mut meta = crate::library::read_track(&path)
                .map(|t| t.metadata)
                .unwrap_or_default();
            let mut selected = Vec::new();
            let mut updated_keys = Vec::new();
            let mut skipped_keys = Vec::new();
            for (k, v) in fields_obj {
                let Some(field) = metadata_field_by_key(k) else {
                    bail!("不支持的标签字段：{k}");
                };
                if field == crate::library::MetadataField::Cover {
                    bail!("请使用 ctx.library.embedCover 写入封面");
                }
                let text = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Null => String::new(),
                    other => other.to_string(),
                };
                if !overwrite_all && !metadata_field_value(&meta, field).trim().is_empty() {
                    skipped_keys.push(k.clone());
                    continue;
                }
                set_metadata_field_value(&mut meta, field, text);
                selected.push(field);
                updated_keys.push(k.clone());
            }
            if !dry_run && !selected.is_empty() {
                crate::library::write_selected_fields(&path, &meta, &selected)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "dryRun": dry_run,
                "updatedFields": updated_keys,
                "skippedFields": skipped_keys,
            }))
        }
        "library.clearTags" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let keys = args["keys"].as_array().context("keys 必须是字段名数组")?;
            let mut meta = crate::library::read_track(&path)
                .map(|t| t.metadata)
                .unwrap_or_default();
            let mut selected = Vec::new();
            let mut cleared = Vec::new();
            for item in keys {
                let key = item.as_str().unwrap_or_default();
                let Some(field) = metadata_field_by_key(key) else {
                    continue;
                };
                if field == crate::library::MetadataField::Cover {
                    continue;
                }
                set_metadata_field_value(&mut meta, field, String::new());
                selected.push(field);
                cleared.push(key.to_owned());
            }
            if !dry_run && !selected.is_empty() {
                crate::library::write_selected_fields(&path, &meta, &selected)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "dryRun": dry_run,
                "clearedFields": cleared,
            }))
        }
        "library.hasCover" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let has = crate::library::read_cover(&path).ok().flatten().is_some();
            Ok(serde_json::Value::Bool(has))
        }
        "library.exportCover" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let out_path = validate_script_abs_path(args["outPath"].as_str().unwrap_or_default())?;
            let overwrite = args["overwrite"].as_bool().unwrap_or(false);
            let Some(bytes) = crate::library::read_cover(&path)? else {
                return Ok(serde_json::json!({
                    "ok": false,
                    "hasCover": false,
                    "path": out_path.to_string_lossy(),
                    "bytes": 0,
                    "skipped": true,
                    "dryRun": dry_run,
                }));
            };
            if !overwrite && out_path.exists() {
                return Ok(serde_json::json!({
                    "ok": false,
                    "hasCover": true,
                    "path": out_path.to_string_lossy(),
                    "bytes": bytes.len(),
                    "skipped": true,
                    "dryRun": dry_run,
                }));
            }
            if !dry_run {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&out_path, bytes.as_slice())?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "hasCover": true,
                "path": out_path.to_string_lossy(),
                "bytes": bytes.len(),
                "skipped": false,
                "dryRun": dry_run,
            }))
        }
        "library.embedCover" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let source = args["image"].as_str().unwrap_or_default().trim();
            if source.is_empty() {
                bail!("缺少封面图片路径或 URL");
            }
            if dry_run {
                return Ok(serde_json::json!({
                    "ok": true,
                    "bytes": 0,
                    "dryRun": true,
                }));
            }
            let bytes = if source.starts_with("http://") || source.starts_with("https://") {
                script_http_get_bytes(source, None, 10 * 1024 * 1024)?
            } else {
                let img_path = validate_script_abs_path(source)?;
                let data = fs::read(&img_path)?;
                if data.len() > 10 * 1024 * 1024 {
                    bail!("封面文件超过 10 MiB 限制");
                }
                data
            };
            let len = bytes.len();
            let mut meta = crate::library::read_track(&path)
                .map(|t| t.metadata)
                .unwrap_or_default();
            meta.cover = Some(Arc::new(bytes));
            crate::library::write_selected_fields(
                &path,
                &meta,
                &[crate::library::MetadataField::Cover],
            )?;
            Ok(serde_json::json!({
                "ok": true,
                "bytes": len,
                "dryRun": false,
            }))
        }
        "fs.scanAudio" => {
            let dir = validate_script_abs_path(args["dir"].as_str().unwrap_or_default())?;
            let (_, files) = collect_workspace_files(&dir)?;
            let audio: Vec<String> = files
                .into_iter()
                .filter(|p| crate::domain::supported_audio_path(p))
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            Ok(serde_json::Value::Array(
                audio.into_iter().map(serde_json::Value::String).collect(),
            ))
        }
        "fs.scanFiles" => {
            let dir = validate_script_abs_path(args["dir"].as_str().unwrap_or_default())?;
            let exts: Vec<String> = args["extensions"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let (_, files) = collect_workspace_files(&dir)?;
            let matched: Vec<String> = files
                .into_iter()
                .filter(|p| {
                    exts.is_empty()
                        || p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            exts.iter().any(|want| want == &e.to_ascii_lowercase())
                        })
                })
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            Ok(serde_json::Value::Array(
                matched.into_iter().map(serde_json::Value::String).collect(),
            ))
        }
        "fs.exists" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            Ok(serde_json::Value::Bool(path.exists()))
        }
        "fs.stat" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let meta = fs::metadata(&path).ok();
            let (modified_ms, created_ms) = if meta.is_some() {
                crate::library::file_times(&path)
            } else {
                (0, 0)
            };
            Ok(serde_json::json!({
                "exists": meta.is_some(),
                "isFile": meta.as_ref().is_some_and(|m| m.is_file()),
                "isDir": meta.as_ref().is_some_and(|m| m.is_dir()),
                "sizeBytes": meta.as_ref().map_or(0, |m| m.len()),
                "modifiedMs": modified_ms,
                "createdMs": created_ms,
                "fileName": path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                "stem": path.file_stem().map(|n| n.to_string_lossy()).unwrap_or_default(),
                "extension": path.extension().map(|n| n.to_string_lossy()).unwrap_or_default(),
                "parentDir": path.parent().map(|p| p.to_string_lossy()).unwrap_or_default(),
            }))
        }
        "fs.ensureDir" => {
            let dir = validate_script_abs_path(args["dir"].as_str().unwrap_or_default())?;
            if !dry_run {
                fs::create_dir_all(&dir)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "dir": dir.to_string_lossy(),
                "dryRun": dry_run,
            }))
        }
        "fs.readText" => {
            use std::io::Read;
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let max_bytes = args["maxBytes"]
                .as_u64()
                .unwrap_or(2 * 1024 * 1024)
                .clamp(1024, 4 * 1024 * 1024);
            let mut file = fs::File::open(&path)?;
            let mut buf = Vec::new();
            (&mut file).take(max_bytes + 1).read_to_end(&mut buf)?;
            if buf.len() as u64 > max_bytes {
                bail!("文本文件超过 {max_bytes} 字节限制");
            }
            let text = String::from_utf8(buf).context("文件不是有效的 UTF-8 文本")?;
            Ok(serde_json::Value::String(text))
        }
        "fs.writeText" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let text = args["content"].as_str().context("content 必须是字符串")?;
            let overwrite = args["overwrite"].as_bool().unwrap_or(false);
            if text.len() > 4 * 1024 * 1024 {
                bail!("写入文本超过 4 MiB 限制");
            }
            if !overwrite && path.exists() {
                return Ok(serde_json::json!({
                    "ok": false,
                    "path": path.to_string_lossy(),
                    "bytes": text.len(),
                    "skipped": true,
                    "dryRun": dry_run,
                }));
            }
            if !dry_run {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, text)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "path": path.to_string_lossy(),
                "bytes": text.len(),
                "skipped": false,
                "dryRun": dry_run,
            }))
        }
        "fs.rename" => Ok(serde_json::json!({
            "kind": "rename",
            "template": args["pattern"].as_str().unwrap_or_default(),
        })),
        "fs.move" => Ok(serde_json::json!({
            "kind": "move",
            "template": args["dir"].as_str().unwrap_or_default(),
        })),
        "fs.copy" => Ok(serde_json::json!({
            "kind": "copy",
            "template": args["dir"].as_str().unwrap_or_default(),
        })),
        "lyrics.search" => {
            let song = song_from_value(&args["query"]);
            if song.title.trim().is_empty() && song.artist.trim().is_empty() {
                bail!("请提供搜索关键词或歌曲元数据");
            }
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let settings = crate::settings::load_settings();
            match rt.block_on(crate::matching::best_matching_lyrics(
                &provider, &song, &settings,
            )) {
                Ok(text) => Ok(serde_json::json!({ "found": true, "text": text })),
                Err(_) => Ok(serde_json::json!({ "found": false, "text": "" })),
            }
        }
        "lyrics.searchCandidates" => {
            let song = song_from_value(&args["query"]);
            let query = format!("{} {}", song.title, song.artist).trim().to_owned();
            if query.is_empty() {
                return Ok(serde_json::json!({ "count": 0, "candidates": [] }));
            }
            let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 30) as usize;
            let mut settings = crate::settings::load_settings();
            settings.plugin_match_capability = Some("getLyrics".into());
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let songs = rt
                .block_on(crate::matching::search_candidates(
                    &provider, &query, &settings,
                ))
                .unwrap_or_default();
            let candidates: Vec<serde_json::Value> = songs
                .into_iter()
                .take(limit)
                .map(|s| {
                    let source = s.source_label();
                    serde_json::json!({
                        "provider_id": s.provider_id,
                        "platform": s.platform,
                        "source": source,
                        "id": s.id,
                        "title": s.title,
                        "artist": s.artist,
                        "album": s.album,
                        "duration_seconds": s.duration_seconds,
                    })
                })
                .collect();
            Ok(serde_json::json!({ "count": candidates.len(), "candidates": candidates }))
        }
        "lyrics.readSidecarLrc" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let lrc_path = crate::library::sidecar_lrc_path(&path);
            let ttml_path = path.with_extension("ttml");
            let found_path = if lrc_path.is_file() {
                Some(lrc_path)
            } else if ttml_path.is_file() {
                Some(ttml_path)
            } else {
                None
            };
            if let Some(p) = found_path {
                let text = fs::read_to_string(&p).unwrap_or_default();
                Ok(serde_json::json!({ "found": true, "path": p.to_string_lossy(), "text": text }))
            } else {
                Ok(serde_json::json!({ "found": false, "path": "", "text": "" }))
            }
        }
        "lyrics.shiftTime" => {
            let text = args["text"].as_str().unwrap_or_default();
            let offset_ms = args["offsetMs"].as_i64().unwrap_or(0);
            let mut doc = crate::lyrics::Document::parse(text);
            let all: Vec<usize> = (0..doc.lines.len()).collect();
            doc.shift(&all, offset_ms);
            let output = if doc.word_sync {
                crate::lyrics::Output::Enhanced
            } else {
                crate::lyrics::Output::Lrc
            };
            Ok(serde_json::Value::String(doc.render(output)))
        }
        "lyrics.splitSyllables" => {
            let text = args["text"].as_str().unwrap_or_default();
            Ok(serde_json::json!(crate::syllables::tokenize(text, true)))
        }
        "lyrics.parse" => {
            let text = args["text"].as_str().unwrap_or_default();
            let doc = crate::lyrics::Document::parse(text);
            let word_count: usize = doc.lines.iter().map(|l| l.words.len()).sum();
            let lines: Vec<serde_json::Value> = doc
                .lines
                .iter()
                .map(|l| {
                    serde_json::json!({
                        "timeMs": l.time_ms,
                        "endMs": l.end_ms,
                        "text": l.text,
                        "translation": l.translation,
                        "romanization": l.romanization,
                        "voice": l.voice,
                    })
                })
                .collect();
            Ok(serde_json::json!({
                "lineCount": lines.len(),
                "wordCount": word_count,
                "isWordSynced": doc.word_sync,
                "lines": lines,
            }))
        }
        "lyrics.convert" => {
            let text = args["text"].as_str().unwrap_or_default();
            let format = args["format"]
                .as_str()
                .unwrap_or("lrc")
                .trim()
                .to_ascii_lowercase();
            let doc = crate::lyrics::Document::parse(text);
            let out = match format.as_str() {
                "lrc" => doc.render(crate::lyrics::Output::Lrc),
                "elrc" | "enhanced" => doc.render(crate::lyrics::Output::Enhanced),
                "ttml" => doc.render(crate::lyrics::Output::Ttml),
                "spl" => doc.render(crate::lyrics::Output::Spl),
                "plain" | "txt" => doc
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                other => bail!("不支持的目标歌词格式：{other}"),
            };
            Ok(serde_json::Value::String(out))
        }
        "lyrics.convertChinese" => {
            let text = args["text"].as_str().unwrap_or_default();
            let to_traditional = args["toTraditional"].as_bool().unwrap_or(false);
            let out = crate::lyrics::convert_chinese(text, to_traditional)?;
            Ok(serde_json::Value::String(out))
        }
        "lyrics.writeEmbedded" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let text = args["text"].as_str().unwrap_or_default();
            let normalized = crate::lyrics::embedded_lrc(text);
            if !dry_run {
                let mut meta = crate::library::read_track(&path)
                    .map(|t| t.metadata)
                    .unwrap_or_default();
                meta.lyrics = normalized.clone();
                crate::library::write_selected_fields(
                    &path,
                    &meta,
                    &[crate::library::MetadataField::Lyrics],
                )?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "bytes": normalized.len(),
                "dryRun": dry_run,
            }))
        }
        "lyrics.writeSidecarLrc" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let text = args["text"].as_str().unwrap_or_default();
            let overwrite = args["overwrite"].as_bool().unwrap_or(false);
            let lrc_path = crate::library::sidecar_lrc_path(&path);
            let content = crate::lyrics::sidecar_text(text);
            if !overwrite && lrc_path.exists() {
                return Ok(serde_json::json!({
                    "ok": false,
                    "lrcPath": lrc_path.to_string_lossy(),
                    "bytes": content.len(),
                    "skipped": true,
                    "dryRun": dry_run,
                }));
            }
            if !dry_run {
                fs::write(&lrc_path, &content)?;
            }
            Ok(serde_json::json!({
                "ok": true,
                "lrcPath": lrc_path.to_string_lossy(),
                "bytes": content.len(),
                "skipped": false,
                "dryRun": dry_run,
            }))
        }
        "search.songs" => {
            let query = args["query"].as_str().unwrap_or_default().trim();
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
            if query.is_empty() {
                return Ok(serde_json::json!([]));
            }
            let platform_filter = args["options"]["platform"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "auto")
                .map(str::to_ascii_lowercase);
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let enabled = match platform_filter.as_deref() {
                Some("netease") => [true, false, false],
                Some("qq") => [false, true, false],
                Some("kugou") => [false, false, true],
                _ => [true, true, true],
            };
            let (songs, _) = rt.block_on(provider.search_enabled(query, enabled))?;
            let out: Vec<serde_json::Value> = songs
                .into_iter()
                .filter(|s| {
                    platform_filter
                        .as_deref()
                        .is_none_or(|p| s.platform.eq_ignore_ascii_case(p))
                })
                .take(limit)
                .map(|s| {
                    let qualities: Vec<serde_json::Value> = s
                        .qualities()
                        .iter()
                        .map(|q| {
                            serde_json::json!({
                                "id": q.id,
                                "label": q.label,
                                "detail": q.detail,
                                "is_effect": crate::domain::is_effect_quality(q.id.as_ref()),
                            })
                        })
                        .collect();
                    serde_json::json!({
                        "provider_id": s.provider_id,
                        "platform": s.platform,
                        "source_name": s.source_label(),
                        "id": s.id,
                        "title": s.title,
                        "artist": s.artist,
                        "album": s.album,
                        "duration_seconds": s.duration_seconds,
                        "cover_url": s.cover_url,
                        "qualities": qualities,
                    })
                })
                .collect();
            Ok(serde_json::Value::Array(out))
        }
        "search.qualities" => {
            let mut song = song_from_value(&args["song"]);
            let probe_sizes = args["options"]["probeSizes"]
                .as_bool()
                .or_else(|| args["options"]["probe_sizes"].as_bool())
                .unwrap_or(true);
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            if song.id.trim().is_empty() {
                let query = format!("{} {}", song.title, song.artist).trim().to_owned();
                if query.is_empty() {
                    bail!("请提供曲目 {{ platform, id }} 或搜索关键词");
                }
                let (songs, _) = rt.block_on(provider.search_all(&query))?;
                song = songs.into_iter().next().context("未搜索到目标曲目")?;
            }
            let versions = rt.block_on(provider.inspect_qualities(&song, probe_sizes));
            Ok(serde_json::to_value(versions)?)
        }
        "search.tags" => {
            let query = args["query"].as_str().unwrap_or_default().trim();
            if query.is_empty() {
                return Ok(serde_json::json!({ "count": 0, "candidates": [] }));
            }
            let cap = args["capability"]
                .as_str()
                .unwrap_or("searchSongs")
                .to_owned();
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
            let mut settings = crate::settings::load_settings();
            settings.plugin_match_capability = Some(cap);
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let songs = rt
                .block_on(crate::matching::search_candidates(
                    &provider, query, &settings,
                ))
                .unwrap_or_default();
            let candidates: Vec<serde_json::Value> = songs
                .into_iter()
                .take(limit)
                .map(|s| {
                    let source_label = s.source_label();
                    serde_json::json!({
                        "provider_id": s.provider_id,
                        "title": s.title,
                        "artist": s.artist,
                        "album": s.album,
                        "platform": s.platform,
                        "source": source_label,
                        "id": s.id,
                        "durationSeconds": s.duration_seconds,
                        "coverUrl": s.cover_url,
                    })
                })
                .collect();
            Ok(serde_json::json!({
                "count": candidates.len(),
                "candidates": candidates,
            }))
        }
        "search.covers" => {
            let query = args["query"].as_str().unwrap_or_default().trim();
            if query.is_empty() {
                return Ok(serde_json::json!({ "count": 0, "candidates": [] }));
            }
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
            let mut settings = crate::settings::load_settings();
            settings.plugin_match_capability = Some("searchCovers".into());
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let songs = rt
                .block_on(crate::matching::search_candidates(
                    &provider, query, &settings,
                ))
                .unwrap_or_default();
            let candidates: Vec<serde_json::Value> = songs
                .into_iter()
                .filter(|s| s.cover_url.as_deref().is_some_and(|u| !u.trim().is_empty()))
                .take(limit)
                .map(|s| {
                    let source_label = s.source_label();
                    serde_json::json!({
                        "title": s.title,
                        "artist": s.artist,
                        "album": s.album,
                        "platform": s.platform,
                        "source": source_label,
                        "id": s.id,
                        "coverUrl": s.cover_url,
                    })
                })
                .collect();
            Ok(serde_json::json!({
                "count": candidates.len(),
                "candidates": candidates,
            }))
        }
        "download.tracks" | "download.tracksDetailed" => {
            let detailed = op == "download.tracksDetailed";
            let tracks: Vec<run_plan::PlaylistTrack> =
                serde_json::from_value(args["tracks"].clone()).context("下载曲目列表格式无效")?;
            let output_dir =
                validate_script_abs_path(args["outputDir"].as_str().unwrap_or_default())?;
            let (quality, opts) =
                parse_script_download_options(&args["quality"], &args["skipExisting"])?;
            let settings = opts.settings(crate::settings::load_settings());
            if dry_run {
                let preview: Vec<String> = tracks
                    .iter()
                    .map(|track| {
                        track
                            .preview_path(
                                &output_dir,
                                &quality,
                                opts.platform.as_deref(),
                                &settings,
                            )
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect();
                if detailed {
                    let items: Vec<serde_json::Value> = tracks
                        .iter()
                        .zip(preview.iter())
                        .map(|(t, p)| {
                            serde_json::json!({
                                "ok": true,
                                "status": "downloaded",
                                "path": p,
                                "title": t.title,
                                "artist": t.artist,
                                "album": t.album,
                                "requested_quality": quality,
                                "size_source": "unknown",
                                "simulated": true,
                                "dryRun": true,
                            })
                        })
                        .collect();
                    return Ok(serde_json::json!({
                        "ok": true,
                        "dryRun": true,
                        "simulated": true,
                        "succeeded": items.len(),
                        "reused": 0,
                        "skipped": 0,
                        "failed": 0,
                        "files": preview,
                        "items": items,
                    }));
                }
                return Ok(serde_json::Value::Array(
                    preview.into_iter().map(serde_json::Value::String).collect(),
                ));
            }
            let rt = shared_worker_runtime()?;
            let provider = Arc::new(shared_worker_provider()?);
            let concurrency = opts
                .concurrency
                .unwrap_or(settings.download_concurrency)
                .clamp(1, 8);
            let downloader = Arc::new(crate::download::DownloadManager::new(concurrency)?);
            downloader.configure(concurrency, settings.download_connections);
            downloader.set_naming(
                settings.download_filename_template,
                settings.download_folder_mode,
            );
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            fs::create_dir_all(&output_dir)?;
            let outcomes = rt.block_on(async {
                use futures_util::stream::{self, StreamExt};
                let indexed: Vec<(usize, crate::domain::DownloadOutcome)> =
                    stream::iter(tracks.into_iter().enumerate())
                        .map(|(idx, track)| {
                            let provider = provider.clone();
                            let downloader = downloader.clone();
                            let output_dir = output_dir.clone();
                            let cancel = cancel.clone();
                            let quality = quality.clone();
                            let platform = opts.platform.clone();
                            let size_policy = opts.size_policy.clone();
                            let skip_existing = opts.skip_existing;
                            let allow_downgrade = opts.allow_downgrade;
                            async move {
                                let outcome = download_one_track(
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
                                    &cancel,
                                )
                                .await;
                                (idx, outcome)
                            }
                        })
                        .buffer_unordered(concurrency)
                        .collect()
                        .await;
                let mut sorted = indexed;
                sorted.sort_unstable_by_key(|(idx, _)| *idx);
                sorted.into_iter().map(|(_, o)| o).collect::<Vec<_>>()
            });
            let files: Vec<String> = outcomes
                .iter()
                .filter_map(|o| o.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
                .collect();
            if detailed {
                let reused = outcomes.iter().filter(|o| o.reused).count();
                let skipped = outcomes.iter().filter(|o| o.skipped && !o.reused).count();
                let failed = outcomes.iter().filter(|o| !o.ok && !o.skipped).count();
                let succeeded = outcomes.iter().filter(|o| o.ok && !o.reused).count();
                Ok(serde_json::json!({
                    "ok": failed == 0,
                    "dryRun": false,
                    "simulated": false,
                    "succeeded": succeeded,
                    "reused": reused,
                    "skipped": skipped,
                    "failed": failed,
                    "files": files,
                    "items": outcomes,
                }))
            } else {
                Ok(serde_json::Value::Array(
                    files.into_iter().map(serde_json::Value::String).collect(),
                ))
            }
        }
        "download.song" => {
            let song = song_from_value(&args["query"]);
            let output_dir =
                validate_script_abs_path(args["outputDir"].as_str().unwrap_or_default())?;
            let (quality, opts) =
                parse_script_download_options(&args["quality"], &args["skipExisting"])?;
            let query = format!("{} {}", song.title, song.artist).trim().to_owned();
            if query.is_empty() && song.id.trim().is_empty() {
                bail!("请提供歌曲关键词或曲目对象");
            }
            let settings = opts.settings(crate::settings::load_settings());
            if dry_run {
                let preview = preview_download_path(&output_dir, &song, &quality, &settings);
                return Ok(serde_json::json!({
                    "ok": true,
                    "status": "downloaded",
                    "path": preview.to_string_lossy(),
                    "requested_quality": quality,
                    "size_source": "unknown",
                    "reused": false,
                    "skipped": false,
                    "simulated": true,
                    "dryRun": true,
                }));
            }
            let rt = shared_worker_runtime()?;
            let provider = shared_worker_provider()?;
            let downloader = crate::download::DownloadManager::new(1)?;
            downloader.configure(1, settings.download_connections);
            downloader.set_naming(
                settings.download_filename_template,
                settings.download_folder_mode,
            );
            let cancel = std::sync::atomic::AtomicBool::new(false);
            fs::create_dir_all(&output_dir)?;
            let direct_song = (!song.id.trim().is_empty()).then_some(song.clone());
            let outcome = rt.block_on(download_one_track(
                &provider,
                &downloader,
                &run_plan::PlaylistTrack {
                    title: song.title.clone(),
                    artist: song.artist.clone(),
                    album: song.album.clone(),
                    duration_seconds: song.duration_seconds,
                    ..Default::default()
                },
                direct_song,
                &output_dir,
                &quality,
                opts.platform.as_deref(),
                opts.skip_existing,
                opts.allow_downgrade,
                opts.size_policy.as_ref(),
                &cancel,
            ));
            let mut val = serde_json::to_value(&outcome)?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert("dryRun".into(), serde_json::json!(false));
                obj.insert("simulated".into(), serde_json::json!(false));
            }
            Ok(val)
        }
        "match.auto" => {
            let path = validate_script_abs_path(args["path"].as_str().unwrap_or_default())?;
            let opts = &args["options"];
            let matched = run_plan::PlannedAutoMatch {
                scope: opts["scope"].as_str().unwrap_or("all").to_owned(),
                overwrite: opts["overwrite"]
                    .as_str()
                    .unwrap_or("blank_only")
                    .to_owned(),
                embed_lyrics: opts["embed_lyrics"].as_bool().unwrap_or(true),
                save_lrc: opts["save_lrc"].as_bool().unwrap_or(false),
            };
            if dry_run {
                return Ok(serde_json::json!({
                    "ok": true,
                    "dryRun": true,
                    "simulated": true,
                    "path": path.to_string_lossy(),
                    "effective_scope": matched.scope,
                    "overwrite": matched.overwrite,
                    "embed_lyrics": matched.embed_lyrics,
                    "save_lrc": matched.save_lrc,
                    "message": "预览：将按策略自动匹配标签/歌词/封面"
                }));
            }
            let settings = crate::settings::load_settings();
            let provider = shared_worker_provider()?;
            let report =
                run_plan::execute_auto_match_detailed(&path, &matched, &settings, Some(&provider))?;
            Ok(auto_match_report_json(&path, &report))
        }
        "match.autoBatch" => {
            let paths: Vec<PathBuf> = args["paths"]
                .as_array()
                .context("paths 必须是文件路径数组")?
                .iter()
                .filter_map(|v| v.as_str())
                .map(validate_script_abs_path)
                .collect::<Result<_>>()?;
            let opts = &args["options"];
            let matched = run_plan::PlannedAutoMatch {
                scope: opts["scope"].as_str().unwrap_or("all").to_owned(),
                overwrite: opts["overwrite"]
                    .as_str()
                    .unwrap_or("blank_only")
                    .to_owned(),
                embed_lyrics: opts["embed_lyrics"].as_bool().unwrap_or(true),
                save_lrc: opts["save_lrc"].as_bool().unwrap_or(false),
            };
            if dry_run {
                let items: Vec<serde_json::Value> = paths
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "ok": true,
                            "dryRun": true,
                            "simulated": true,
                            "path": p.to_string_lossy(),
                            "effective_scope": matched.scope,
                            "message": "预览：将按策略自动匹配标签/歌词/封面"
                        })
                    })
                    .collect();
                return Ok(serde_json::json!({
                    "ok": true,
                    "dryRun": true,
                    "simulated": true,
                    "succeeded": items.len(),
                    "failed": 0,
                    "items": items,
                }));
            }
            let settings = Arc::new(crate::settings::load_settings());
            let concurrency = opts["concurrency"]
                .as_u64()
                .map(|n| n as usize)
                .unwrap_or(settings.match_concurrency)
                .clamp(1, 16);
            let provider = Arc::new(shared_worker_provider()?);
            let rt = shared_worker_runtime()?;
            let results = rt.block_on(async {
                use futures_util::stream::{self, StreamExt};
                let mut indexed: Vec<(usize, serde_json::Value, bool)> =
                    stream::iter(paths.into_iter().enumerate())
                        .map(|(idx, path)| {
                            let provider = provider.clone();
                            let settings = settings.clone();
                            let scope = matched.scope.clone();
                            let overwrite = matched.overwrite.clone();
                            let embed_lyrics = matched.embed_lyrics;
                            let save_lrc = matched.save_lrc;
                            async move {
                                let m = run_plan::PlannedAutoMatch {
                                    scope,
                                    overwrite,
                                    embed_lyrics,
                                    save_lrc,
                                };
                                match run_plan::execute_auto_match_detailed_async(
                                    &path, &m, &settings, &provider,
                                )
                                .await
                                {
                                    Ok(report) => {
                                        let ok = report.ok;
                                        (idx, auto_match_report_json(&path, &report), ok)
                                    }
                                    Err(err) => (
                                        idx,
                                        serde_json::json!({
                                            "ok": false,
                                            "dryRun": false,
                                            "path": path.to_string_lossy(),
                                            "error": format!("{err:#}"),
                                        }),
                                        false,
                                    ),
                                }
                            }
                        })
                        .buffer_unordered(concurrency)
                        .collect()
                        .await;
                indexed.sort_unstable_by_key(|(idx, _, _)| *idx);
                indexed
            });
            let succeeded = results.iter().filter(|(_, _, ok)| *ok).count();
            let failed = results.len() - succeeded;
            let items: Vec<serde_json::Value> = results.into_iter().map(|(_, v, _)| v).collect();
            Ok(serde_json::json!({
                "ok": failed == 0,
                "dryRun": false,
                "succeeded": succeeded,
                "failed": failed,
                "items": items,
            }))
        }
        "match.fetchMetadata" => {
            let song = song_from_value(&args["song"]);
            let fields: Vec<crate::library::MetadataField> = args["fields"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().and_then(metadata_field_by_key))
                        .collect()
                })
                .filter(|v: &Vec<_>| !v.is_empty())
                .unwrap_or_else(|| crate::library::MetadataField::ALL.to_vec());
            let settings = crate::settings::load_settings();
            let provider = shared_worker_provider()?;
            let rt = shared_worker_runtime()?;
            let (meta, warnings) = rt.block_on(crate::matching::candidate_metadata(
                &provider, &song, &fields, &settings,
            ))?;
            Ok(serde_json::json!({
                "metadata": {
                    "title": meta.title,
                    "artist": meta.artist,
                    "album": meta.album,
                    "album_artist": meta.album_artist,
                    "genre": meta.genre,
                    "year": meta.year,
                    "track_number": meta.track_number,
                    "lyrics": meta.lyrics,
                    "has_cover": meta.has_cover,
                    "cover_bytes": meta.cover.as_ref().map(|c| c.len()),
                    "extra": meta.extra,
                },
                "warnings": warnings,
            }))
        }
        "http.getText" => {
            let url = args["url"].as_str().unwrap_or_default();
            let headers = args["headers"].as_object();
            let bytes = script_http_get_bytes(url, headers, 2 * 1024 * 1024)?;
            let text = String::from_utf8(bytes).context("HTTP 响应不是 UTF-8 文本")?;
            Ok(serde_json::Value::String(text))
        }
        "http.getJson" => {
            let url = args["url"].as_str().unwrap_or_default();
            let headers = args["headers"].as_object();
            let bytes = script_http_get_bytes(url, headers, 2 * 1024 * 1024)?;
            let val: serde_json::Value =
                serde_json::from_slice(&bytes).context("HTTP 响应不是有效 JSON")?;
            Ok(val)
        }
        _ => bail!("未知的宿主接口：{op}"),
    }
}

fn evaluate_js_request(
    code: &str,
    items: &[serde_json::Value],
    input: &serde_json::Value,
    dry_run: bool,
    policy: host_api::Policy,
) -> Result<ActionWorkerResponse> {
    use rquickjs::{Context as JsContext, Function, Runtime};
    use std::{cell::RefCell, rc::Rc};

    let runtime = Runtime::new()?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let js_started = std::time::Instant::now();
    let host_millis = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let interrupt_millis = host_millis.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        js_started.elapsed().as_millis().saturating_sub(u128::from(
            interrupt_millis.load(std::sync::atomic::Ordering::Relaxed),
        )) >= 28_000
    })));
    let context = JsContext::full(&runtime)?;
    let logs = Rc::new(RefCell::new(Vec::<String>::new()));
    let output_logs = logs.clone();
    let effects = Rc::new(RefCell::new(Vec::new()));
    let recorded = effects.clone();
    context.with(|ctx| -> Result<()> {
        let globals = ctx.globals();
        let log = Function::new(ctx.clone(), move |level: String, message: String| {
            let mut entries = output_logs.borrow_mut();
            if entries.len() < 200 {
                entries.push(format!(
                    "{}: {}",
                    level.chars().take(16).collect::<String>(),
                    message.chars().take(2048).collect::<String>()
                ));
            }
        })?;
        let host = Function::new(ctx.clone(), move |op: String, arg_json: String| -> String {
            let result = (|| -> Result<serde_json::Value> {
                let args = serde_json::from_str(&arg_json)?;
                let started = std::time::Instant::now();
                let result = host_api::dispatch(&op, &args, dry_run, &policy, &mut recorded.borrow_mut())
                    .unwrap_or_else(|| workbench_host_call(&op, &arg_json, dry_run));
                if !dry_run && matches!(op.as_str(), "process.run" | "download.song" | "download.tracks" | "download.tracksDetailed" | "match.autoBatch" | "match.auto") {
                    host_millis.fetch_add(started.elapsed().as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
                }
                result
            })();
            match result {
                Ok(value) => serde_json::json!({ "value": value }).to_string(),
                Err(error) => serde_json::json!({ "error": format!("{error:#}") }).to_string(),
            }
        })?;
        globals.set("__actionLog", log)?;
        globals.set("__hostCall", host)?;
        globals.set("__dryRun", dry_run)?;
        globals.set("__actionItems", serde_json::to_string(items)?)?;
        globals.set("__actionInput", serde_json::to_string(input)?)?;
        ctx.eval::<(), _>("globalThis.__actionValues = null; globalThis.__actionError = null;")?;
        let describe_qjs_err = |ctx: &rquickjs::Ctx<'_>, stage: &str, err: rquickjs::Error| {
            let caught = rquickjs::CaughtError::from_error(ctx, err);
            anyhow::anyhow!("{stage}失败：{caught}")
        };
        ctx.eval::<(), _>(code)
            .map_err(|err| describe_qjs_err(&ctx, "动作源码解析/初始化", err))?;
        ctx.eval::<(), _>(
            r#"
            if (typeof run !== "function") throw new Error("动作必须定义 run(ctx, item, input)");
            const __invokeHost = (op, payload) => {
              const raw = __hostCall(op, JSON.stringify(payload || {}));
              const parsed = JSON.parse(raw);
              if (parsed.error) throw new Error(parsed.error);
              return parsed.value;
            };
            const __ctx = {
              dryRun: Boolean(__dryRun),
              log: (level, message) => __actionLog(String(level), String(message)),
              checkCancelled: () => false,
              reportProgress: (stage) => {
                if (stage !== undefined && stage !== null && String(stage).trim()) {
                  __actionLog("info", "[进度] " + String(stage));
                }
              },
              path: {
                join: (...parts) => parts.filter(p => p !== undefined && p !== null && String(p) !== "").map(String).join("/").replace(/\/+/g, "/"),
                dirname: (p) => {
                  const s = String(p || "").replace(/\\/g, "/");
                  const idx = s.lastIndexOf("/");
                  return idx >= 0 ? s.slice(0, idx) : "";
                },
                basename: (p) => {
                  const s = String(p || "").replace(/\\/g, "/");
                  const idx = s.lastIndexOf("/");
                  return idx >= 0 ? s.slice(idx + 1) : s;
                },
                stem: (p) => {
                  const base = __ctx.path.basename(p);
                  const dot = base.lastIndexOf(".");
                  return dot > 0 ? base.slice(0, dot) : base;
                },
                extname: (p) => {
                  const base = __ctx.path.basename(p);
                  const dot = base.lastIndexOf(".");
                  return dot > 0 ? base.slice(dot + 1) : "";
                },
                sanitizeSegment: (text) => String(text || "").replace(/[<>:"/\\|?*\x00-\x1f]/g, "_").replace(/[.\s]+$/, "").trim(),
                renderTemplate: (tpl, vars) => String(tpl || "").replace(/\{([a-zA-Z0-9_]+)\}/g, (_, k) => {
                  const v = vars && vars[k] !== undefined && vars[k] !== null ? String(vars[k]) : "";
                  return __ctx.path.sanitizeSegment(v);
                })
              },
              playlist: {
                parse: (url, limit) => __invokeHost("playlist.parse", { url, limit: limit || 50 }),
                parseText: (text, limit) => __invokeHost("playlist.parseText", { text, limit: limit || 500 }),
                writeM3u: (path, files, overwrite) => __invokeHost("playlist.writeM3u", { path, files, overwrite: Boolean(overwrite) })
              },
              search: {
                songs: (query, limit, options) => __invokeHost("search.songs", { query, limit: limit || 20, options: options || {} }),
                qualities: (song, options) => __invokeHost("search.qualities", { song, options: options || {} }),
                tags: (query, capability, limit) => __invokeHost("search.tags", { query, capability: capability || "searchSongs", limit: limit || 20 }),
                covers: (query, limit) => __invokeHost("search.covers", { query, limit: limit || 20 })
              },
              library: {
                readTags: (path) => __invokeHost("library.readTags", { path }),
                readAudioInfo: (path) => __invokeHost("library.readAudioInfo", { path }),
                inspectQuality: (path) => __invokeHost("library.inspectQuality", { path }),
                compareTags: (path, candidate) => __invokeHost("library.compareTags", { path, candidate }),
                batchReadTags: (paths, options) => __invokeHost("library.batchReadTags", Object.assign({ paths }, options || {})),
                writeTags: (path, fields, overwrite) => __invokeHost("library.writeTags", { path, fields, overwrite: overwrite || "blank_only" }),
                clearTags: (path, keys) => __invokeHost("library.clearTags", { path, keys }),
                hasCover: (path) => __invokeHost("library.hasCover", { path }),
                removeCover: (path) => __invokeHost("library.removeCover", { path }),
                searchLibrary: (query, limit) => __invokeHost("library.searchLibrary", { query, limit }),
                listTracks: (options) => __invokeHost("library.listTracks", options || {}),
                libraryStats: () => __invokeHost("library.libraryStats", {}),
                listFolders: () => __invokeHost("library.listFolders", {}),
                exportCover: (path, outPath, overwrite) => __invokeHost("library.exportCover", { path, outPath, overwrite: Boolean(overwrite) }),
                embedCover: (path, image) => __invokeHost("library.embedCover", { path, image })
              },
              lyrics: {
                search: (query) => __invokeHost("lyrics.search", { query }),
                searchCandidates: (query, limit) => __invokeHost("lyrics.searchCandidates", { query, limit: limit || 10 }),
                readSidecarLrc: (path) => __invokeHost("lyrics.readSidecarLrc", { path }),
                parse: (text) => __invokeHost("lyrics.parse", { text }),
                stats: (text) => {
                  const parsed = __ctx.lyrics.parse(String(text || ""));
                  const lines = Array.isArray(parsed && parsed.lines) ? parsed.lines : [];
                  let timedCount = 0;
                  let translatedCount = 0;
                  let romanizedCount = 0;
                  const voiceSet = {};
                  for (let i = 0; i < lines.length; i++) {
                    const line = lines[i] || {};
                    if (typeof line.timeMs === "number") timedCount++;
                    if (line.translation && String(line.translation).trim()) translatedCount++;
                    if (line.romanization && String(line.romanization).trim()) romanizedCount++;
                    if (line.voice && String(line.voice).trim()) voiceSet[String(line.voice).trim()] = true;
                  }
                  return {
                    lineCount: parsed.lineCount || lines.length,
                    timedCount,
                    wordCount: parsed.wordCount || 0,
                    isWordSynced: Boolean(parsed.isWordSynced),
                    translatedCount,
                    romanizedCount,
                    voices: Object.keys(voiceSet)
                  };
                },
                stripTimestamps: (text) => __ctx.lyrics.convert(String(text || ""), "plain"),
                convert: (text, format) => __invokeHost("lyrics.convert", { text, format: format || "lrc" }),
                shiftTime: (text, offsetMs) => __invokeHost("lyrics.shiftTime", { text, offsetMs: Number(offsetMs || 0) }),
                splitSyllables: (text) => __invokeHost("lyrics.splitSyllables", { text }),
                convertChinese: (text, toTraditional) => __invokeHost("lyrics.convertChinese", { text, toTraditional: Boolean(toTraditional) }),
                writeEmbedded: (path, text) => __invokeHost("lyrics.writeEmbedded", { path, text }),
                writeSidecarLrc: (path, text, overwrite) => __invokeHost("lyrics.writeSidecarLrc", { path, text, overwrite: Boolean(overwrite) })
              },
              fs: {
                scanAudio: (dir) => __invokeHost("fs.scanAudio", { dir }),
                listDir: (dir, recursive) => __invokeHost("fs.listDir", { dir, recursive }),
                dirStats: (dir, recursive) => __invokeHost("fs.dirStats", { dir, recursive: recursive === undefined ? true : Boolean(recursive) }),
                findDuplicates: (dir, options) => __invokeHost("fs.findDuplicates", Object.assign({ dir }, options || {})),
                readJson: (path) => __invokeHost("fs.readJson", { path }),
                writeJson: (path, data, overwrite) => __invokeHost("fs.writeJson", { path, data, overwrite }),
                readCsv: (path, options) => __invokeHost("fs.readCsv", Object.assign({ path }, options || {})),
                writeCsv: (path, rows, options) => __invokeHost("fs.writeCsv", Object.assign({ path, rows }, options || {})),
                copyFile: (src, dst, overwrite) => __invokeHost("fs.copyFile", { src, dst, overwrite }),
                moveFile: (src, dst, overwrite) => __invokeHost("fs.moveFile", { src, dst, overwrite }),
                deleteFile: (path) => __invokeHost("fs.deleteFile", { path }),
                fileHash: (path) => __invokeHost("fs.fileHash", { path }),
                readLines: (path, options) => __invokeHost("fs.readLines", Object.assign({ path }, options || {})),
                appendText: (path, content) => __invokeHost("fs.appendText", { path, content }),
                scanFiles: (dir, extensions) => __invokeHost("fs.scanFiles", { dir, extensions: extensions || [] }),
                exists: (path) => __invokeHost("fs.exists", { path }),
                stat: (path) => __invokeHost("fs.stat", { path }),
                ensureDir: (dir) => __invokeHost("fs.ensureDir", { dir }),
                readText: (path, maxBytes) => __invokeHost("fs.readText", { path, maxBytes }),
                writeText: (path, content, overwrite) => __invokeHost("fs.writeText", { path, content, overwrite: Boolean(overwrite) }),
                rename: (path, pattern) => __invokeHost("fs.rename", { path, pattern }),
                move: (path, dir) => __invokeHost("fs.move", { path, dir }),
                copy: (path, dir) => __invokeHost("fs.copy", { path, dir })
              },
              download: {
                inspectQualities: (song, options) => __invokeHost("search.qualities", { song, options: options || {} }),
                tracks: (tracks, outputDir, quality, skipExisting) => __invokeHost("download.tracks", { tracks, outputDir, quality, skipExisting }),
                tracksDetailed: (tracks, outputDir, quality, skipExisting) => __invokeHost("download.tracksDetailed", { tracks, outputDir, quality, skipExisting }),
                song: (query, outputDir, quality, skipExisting) => __invokeHost("download.song", { query, outputDir, quality, skipExisting })
              },
              match: {
                auto: (path, options) => __invokeHost("match.auto", { path, options }),
                autoBatch: (paths, options) => __invokeHost("match.autoBatch", { paths, options }),
                fetchMetadata: (song, fields) => __invokeHost("match.fetchMetadata", { song, fields })
              },
              http: {
                getText: (url, headers) => __invokeHost("http.getText", { url, headers }),
                getJson: (url, headers) => __invokeHost("http.getJson", { url, headers }),
                postJson: (url, body, headers) => __invokeHost("http.postJson", { url, body, headers }),
                request: (method, url, options) => __invokeHost("http.request", { method, url, options: options || {} }),
                downloadFile: (url, dst, overwrite) => __invokeHost("http.downloadFile", { url, dst, overwrite: Boolean(overwrite) })
              },
              app: {
                getSettings: () => __invokeHost("app.getSettings", {}),
                listPlugins: () => __invokeHost("app.listPlugins", {}),
                listSources: (capability) => __invokeHost("app.listSources", { capability }),
                qualitiesFor: (platform) => __invokeHost("app.qualitiesFor", { platform }),
                supportedAudioExtensions: () => __invokeHost("app.supportedAudioExtensions", {})
              },
              utils: {
                similarity: (a, b) => __invokeHost("utils.similarity", { a, b }),
                safeFilename: (title, artist, format) => __invokeHost("utils.safeFilename", { title, artist, format }),
                hashText: (text) => __invokeHost("utils.hashText", { text }),
                parseFilename: (path) => __invokeHost("utils.parseFilename", { path }),
                regexMatch: (text, pattern, options) => __invokeHost("utils.regexMatch", Object.assign({ text, pattern }, options || {})),
                regexReplace: (text, pattern, replacement, options) => __invokeHost("utils.regexReplace", Object.assign({ text, pattern, replacement }, options || {})),
                normalizeText: (text, mode) => __invokeHost("utils.normalizeText", { text, mode }),
                formatDuration: (value, isMs) => __invokeHost("utils.formatDuration", { value, isMs: Boolean(isMs) }),
                parseDuration: (text) => __invokeHost("utils.parseDuration", { text }),
                now: () => __invokeHost("utils.now", {}),
                chunk: (items, size) => {
                  const arr = Array.isArray(items) ? items : [];
                  const step = Math.max(1, Math.floor(Number(size) || 1));
                  const out = [];
                  for (let i = 0; i < arr.length; i += step) out.push(arr.slice(i, i + step));
                  return out;
                },
                uniqueBy: (items, key) => {
                  const arr = Array.isArray(items) ? items : [];
                  const pick = typeof key === "function" ? key : (item) => (item && key !== undefined ? item[key] : item);
                  const seen = new Set();
                  const out = [];
                  for (let i = 0; i < arr.length; i++) {
                    const k = String(pick(arr[i], i));
                    if (!seen.has(k)) {
                      seen.add(k);
                      out.push(arr[i]);
                    }
                  }
                  return out;
                },
                groupBy: (items, key) => {
                  const arr = Array.isArray(items) ? items : [];
                  const pick = typeof key === "function" ? key : (item) => (item && key !== undefined ? item[key] : "");
                  const out = {};
                  for (let i = 0; i < arr.length; i++) {
                    const k = String(pick(arr[i], i) ?? "");
                    if (!Object.prototype.hasOwnProperty.call(out, k)) out[k] = [];
                    out[k].push(arr[i]);
                  }
                  return out;
                }
              },
              process: {
                run: (program, args, options) => __invokeHost("process.run", { program, args, options })
              }
            };
            (async () => {
              const items = JSON.parse(__actionItems);
              const input = JSON.parse(__actionInput);
              const out = [];
              for (let i = 0; i < items.length; i++) {
                const value = await run(__ctx, items[i], input);
                out.push(value === undefined ? null : value);
              }
              return out;
            })().then(
              values => { globalThis.__actionValues = JSON.stringify(values); },
              error => {
                const detail = error && error.stack
                  ? `${error.name || "Error"}: ${error.message || ""}\n${error.stack}`
                  : String(error);
                globalThis.__actionError = detail;
              }
            );
        "#,
        )
        .map_err(|err| describe_qjs_err(&ctx, "动作入口校验", err))?;
        Ok(())
    })?;
    let mut completed = false;
    for _ in 0..500_000 {
        let ready = context.with(|ctx| -> Result<bool> {
            let globals = ctx.globals();
            let error: Option<String> = globals.get("__actionError")?;
            if let Some(error) = error {
                bail!("动作执行失败：{error}");
            }
            Ok(globals
                .get::<_, Option<String>>("__actionValues")?
                .is_some())
        })?;
        if ready {
            completed = true;
            break;
        }
        if !runtime
            .execute_pending_job()
            .map_err(|_| anyhow::anyhow!("动作异步任务执行失败"))?
        {
            bail!("动作未完成异步请求");
        }
    }
    if !completed {
        bail!("动作超过作业步数上限");
    }
    let values = context.with(|ctx| -> Result<Vec<serde_json::Value>> {
        let serialized: String = ctx.globals().get("__actionValues")?;
        Ok(serde_json::from_str(&serialized)?)
    })?;
    Ok(ActionWorkerResponse {
        value: values.first().cloned(),
        values,
        logs: logs.take(),
        effects: effects.take(),
        error: None,
    })
}

#[cfg(test)]
fn evaluate_js_runner(
    code: &str,
    items: &[serde_json::Value],
    input: &serde_json::Value,
    dry_run: bool,
) -> Result<(Vec<serde_json::Value>, Vec<String>)> {
    let response = evaluate_js_request(code, items, input, dry_run, Default::default())?;
    Ok((response.values, response.logs))
}

#[cfg(test)]
fn evaluate_action_code(request: ActionWorkerRequest) -> Result<(serde_json::Value, Vec<String>)> {
    let items = [request.item];
    let response = evaluate_js_request(
        &request.code,
        &items,
        &request.input,
        request.dry_run,
        request.policy,
    )?;
    Ok((response.value.unwrap_or_default(), response.logs))
}

fn run_action_batch(
    action: &CustomAction,
    items: Vec<serde_json::Value>,
    input: serde_json::Value,
    execution: Option<(&run_plan::RunProgress, Vec<system_actions::SystemAction>)>,
) -> Result<ActionWorkerResponse> {
    validate_action(action)?;
    validate_action_input(&action.inputs, &input)?;
    let dry_run = execution.is_none();
    let (progress, approved_programs) = execution
        .map_or((None, Vec::new()), |(progress, programs)| {
            (Some(progress), programs)
        });
    let has_long_batch = action
        .required_capabilities
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|capability| matches!(capability.as_str(), "download_tracks" | "auto_match"));
    let timeout = if !dry_run && has_long_batch {
        15 * 60
    } else if approved_programs.is_empty() {
        30
    } else {
        system_actions::PROGRAM_TIMEOUT_MAX + 30
    };
    let request = ActionWorkerRequest {
        code: action_source::effective_script_body(action),
        item: serde_json::Value::Null,
        items,
        input,
        dry_run,
        syntax_only: false,
        policy: host_api::Policy {
            capabilities: action.required_capabilities.clone().unwrap_or_default(),
            approved_programs,
        },
    };
    run_action_worker_inner(
        request,
        8,
        ACTION_OUTPUT_LIMIT * 8,
        timeout,
        "动作批量运行",
        progress,
    )
}

fn run_action_worker(
    request: ActionWorkerRequest,
    max_input_mib: usize,
    max_output: usize,
    timeout_seconds: u64,
    label: &str,
) -> Result<ActionWorkerResponse> {
    run_action_worker_inner(
        request,
        max_input_mib,
        max_output,
        timeout_seconds,
        label,
        None,
    )
}

fn run_action_worker_inner(
    request: ActionWorkerRequest,
    max_input_mib: usize,
    max_output: usize,
    timeout_seconds: u64,
    label: &str,
    progress: Option<&run_plan::RunProgress>,
) -> Result<ActionWorkerResponse> {
    use std::{
        io::{Read, Write},
        thread,
        time::{Duration, Instant},
    };
    let sandbox_spec =
        os_sandbox::SandboxSpec::from_policy(request.syntax_only, request.dry_run, &request.policy);
    let request_bytes = serde_json::to_vec(&request)?;
    if request_bytes.len() > max_input_mib * 1024 * 1024 {
        bail!("{label}的输入超过 {max_input_mib} MiB");
    }
    let exe = std::env::current_exe()?;
    let mut guard = os_sandbox::spawn_action_worker(&exe, &sandbox_spec)?;
    let child = guard.child.as_mut().context("动作 worker 未启动")?;
    let stdout = child.stdout.take().context("动作 worker stdout 不可用")?;
    let mut stdin = child.stdin.take().context("动作 worker stdin 不可用")?;
    let deadline = Instant::now() + Duration::from_secs(timeout_seconds);
    let reader = thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout.take(max_output as u64 + 1).read_to_end(&mut output);
        result.map(|_| output)
    });
    let writer = thread::spawn(move || stdin.write_all(&request_bytes));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            guard.child = None;
            break status;
        }
        let cancelled = progress.is_some_and(run_plan::RunProgress::is_cancelled);
        if cancelled || Instant::now() >= deadline {
            drop(guard);
            let _ = writer.join();
            let _ = reader.join();
            if cancelled {
                bail!("{label}已取消");
            }
            bail!("{label}超过 {timeout_seconds} 秒，worker 已终止");
        }
        thread::sleep(Duration::from_millis(20));
    };
    let output = reader
        .join()
        .map_err(|_| anyhow::anyhow!("动作输出读取线程异常"))??;
    let written = writer
        .join()
        .map_err(|_| anyhow::anyhow!("动作输入写入线程异常"))?;
    if output.len() > max_output {
        bail!("{label}的输出超过 {} KiB", max_output / 1024);
    }
    if !status.success() {
        bail!("动作 worker 异常退出（{status}）");
    }
    written.context("无法写入动作 worker 输入")?;
    let response: ActionWorkerResponse = serde_json::from_slice(&output)?;
    if let Some(error) = response.error {
        bail!("{error}");
    }
    Ok(response)
}

#[cfg(test)]
pub(crate) fn check_action_script_syntax(code: &str) -> Result<()> {
    check_action_syntax(code)
}

#[cfg(not(test))]
pub(crate) fn check_action_script_syntax(code: &str) -> Result<()> {
    let request = ActionWorkerRequest {
        code: code.to_owned(),
        item: serde_json::json!({}),
        items: Vec::new(),
        input: serde_json::json!({}),
        dry_run: true,
        syntax_only: true,
        policy: host_api::Policy::default(),
    };
    let _ = run_action_worker(request, 1, ACTION_OUTPUT_LIMIT, 4, "动作语法检查")?;
    Ok(())
}

pub fn run_action_sample(
    action: &CustomAction,
    item: serde_json::Value,
    input: serde_json::Value,
) -> Result<(serde_json::Value, Vec<String>)> {
    validate_action(action)?;
    validate_action_input(&action.inputs, &input)?;
    let request = ActionWorkerRequest {
        code: action_source::effective_script_body(action),
        item,
        items: Vec::new(),
        input,
        dry_run: true,
        syntax_only: false,
        policy: host_api::Policy {
            capabilities: action.required_capabilities.clone().unwrap_or_default(),
            ..Default::default()
        },
    };
    let response = run_action_worker(request, 2, ACTION_OUTPUT_LIMIT, 6, "动作样例运行")?;
    let value = response.value.unwrap_or(serde_json::Value::Null);
    validate_action_output(&action.outputs, &value)?;
    let logs = response
        .logs
        .into_iter()
        .chain(response.effects.into_iter().map(|effect| effect.detail))
        .collect();
    Ok((value, logs))
}

fn validate_action_output(outputs: &[ActionOutput], value: &serde_json::Value) -> Result<()> {
    if outputs.is_empty() {
        return Ok(());
    }
    let object = value.as_object().context("动作必须返回 JSON 对象")?;
    // Allow built-in / planner instruction objects ({ kind: "rename"|"move"|"copy"|"skip", ... })
    // and filter/status dry-run envelopes ({ matched: bool } / { ok: bool, dryRun: bool }) cleanly.
    if object
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|k| matches!(k, "rename" | "move" | "copy" | "skip"))
        || object.contains_key("matched")
        || (object.contains_key("ok") && object.contains_key("dryRun"))
    {
        return Ok(());
    }
    validate_declared_action_output(outputs, object)
}

fn validate_declared_action_output(
    outputs: &[ActionOutput],
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<()> {
    for output in outputs {
        let value = object
            .get(&output.id)
            .with_context(|| format!("动作结果缺少输出：{}", output.id))?;
        let valid = match output.kind {
            InputKind::Text
            | InputKind::File
            | InputKind::Folder
            | InputKind::Choice
            | InputKind::Url => value.is_string(),
            InputKind::Number => value.is_number(),
            InputKind::Boolean => value.is_boolean(),
            InputKind::MultiChoice | InputKind::TrackList | InputKind::AudioFileList => {
                value.is_array()
            }
            InputKind::Json => !value.is_null(),
            InputKind::Arguments => input_validation::valid_arguments(value),
        };
        if !valid {
            bail!("动作输出类型无效：{}", output.id);
        }
    }
    for key in object.keys() {
        if !outputs.iter().any(|output| output.id == *key) {
            bail!("动作返回了未声明的输出：{key}");
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn encode_action_package(action: &CustomAction) -> Result<Vec<u8>> {
    use std::io::Write;
    validate_action(action)?;
    if action.license.trim().is_empty() {
        bail!("动作包必须声明许可证");
    }
    let manifest = ActionPackageManifest {
        format_version: ACTION_PACKAGE_FORMAT_VERSION,
        entry: "action.js".into(),
        action: CustomAction {
            code: String::new(),
            ..action.clone()
        },
    };
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    archive.start_file("manifest.json", options)?;
    archive.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    archive.start_file(&manifest.entry, options)?;
    archive.write_all(action.code.as_bytes())?;
    Ok(archive.finish()?.into_inner())
}

#[cfg(test)]
pub fn decode_action_package(bytes: &[u8]) -> Result<CustomAction> {
    use std::io::Read;

    if bytes.len() > 16 * 1024 * 1024 {
        bail!("动作包超过16 MiB");
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    if archive.len() > 16 {
        bail!("动作包文件过多");
    }
    let mut manifest_bytes = Vec::new();
    archive
        .by_name("manifest.json")
        .context("动作包缺少 manifest.json")?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut manifest_bytes)?;
    if manifest_bytes.len() > 1024 * 1024 {
        bail!("动作清单超过1 MiB");
    }
    let manifest: ActionPackageManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format_version != ACTION_PACKAGE_FORMAT_VERSION {
        bail!("不支持的动作包版本：{}", manifest.format_version);
    }
    let entry = std::path::Path::new(&manifest.entry);
    if entry.is_absolute()
        || entry
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        || manifest.entry.len() > 128
    {
        bail!("动作入口路径无效");
    }
    let mut code = Vec::new();
    archive
        .by_name(&manifest.entry)
        .context("动作入口源码不存在")?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut code)?;
    if code.len() > 1024 * 1024 {
        bail!("动作源码超过1 MiB");
    }
    let mut action = manifest.action;
    action.code = String::from_utf8(code).context("动作源码不是 UTF-8")?;
    for default in [
        builtin_action_definition(&action.id),
        current_builtin_definition(&action.id),
    ]
    .into_iter()
    .flatten()
    {
        if default.version == action.version && default != action {
            bail!("内置动作的出厂修订内容冲突");
        }
    }
    validate_action(&action)?;
    if action.license.trim().is_empty() {
        bail!("动作包必须声明许可证");
    }
    Ok(action)
}

impl WorkflowBundle {
    pub fn from_workflow(workflow: &Workflow, actions: &[CustomAction]) -> Result<Self> {
        let mut workflow = workflow.clone();
        let mut custom_actions = Vec::new();
        for step in &mut workflow.steps {
            let factory = builtin_action_definition(&step.action_id);
            let action = resolve_action(step, actions)
                .or_else(|| {
                    factory.as_ref().filter(|factory| {
                        step.action_version.is_empty() || step.action_version == factory.version
                    })
                })
                .with_context(|| {
                    format!("找不到动作修订 {} {}", step.action_id, step.action_version)
                })?;
            step.action_version = action.version.clone();
            if factory.as_ref() != Some(action) && !custom_actions.contains(action) {
                custom_actions.push(action.clone());
            }
        }
        let bundle = Self {
            format_version: WORKFLOW_FORMAT_VERSION,
            workflows: vec![workflow],
            custom_actions,
        };
        bundle.validate()?;
        Ok(bundle)
    }

    pub fn validate(&self) -> Result<()> {
        if self.format_version != WORKFLOW_FORMAT_VERSION {
            bail!("不支持的流程包版本：{}", self.format_version);
        }
        let mut action_ids = builtin_action_ids().into_iter().collect::<HashSet<_>>();
        let mut revisions = HashSet::new();
        for action in &self.custom_actions {
            validate_action(action)?;
            action_ids.insert(action.id.as_str());
            if !revisions.insert((&action.id, &action.version)) {
                bail!("重复的动作修订：{} {}", action.id, action.version);
            }
        }
        let mut workflow_ids = HashSet::new();
        for workflow in &self.workflows {
            validate_workflow(workflow, &action_ids)?;
            for step in &workflow.steps {
                let factory = builtin_action_definition(&step.action_id);
                let matched = resolve_action(step, &self.custom_actions)
                    .or_else(|| {
                        factory.as_ref().filter(|action| {
                            step.action_version.is_empty() || action.version == step.action_version
                        })
                    })
                    .with_context(|| {
                        format!(
                            "步骤 {} 缺少动作修订 {} {}",
                            step.id, step.action_id, step.action_version
                        )
                    })?;
                validate_step_parameters(step, matched)?;
            }
            if !workflow_ids.insert(workflow.id.as_str()) {
                bail!("流程包包含重复的流程 ID：{}", workflow.id);
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        Ok(serde_json::to_vec_pretty(self)?)
    }

    #[cfg(test)]
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let bundle: Self = serde_json::from_slice(bytes).context("流程文件不是有效的 JSON")?;
        bundle.validate()?;
        Ok(bundle)
    }
}

/// Applies `{param:}` / `{input:}` substitution until stable, so a built-in
/// template can point at a step template that itself references run-time
/// inputs (nested references are otherwise left as literal text).
fn substitute_references_deep(
    template: &str,
    values: &serde_json::Map<String, serde_json::Value>,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<String> {
    let mut current = template.to_string();
    for _ in 0..8 {
        let next = substitute_references(&current, values, flow_inputs)?;
        if next == current {
            return Ok(current);
        }
        current = next;
    }
    Ok(current)
}
fn validate_step_parameters(step: &WorkflowStep, action: &CustomAction) -> Result<()> {
    let mut schema = action.inputs.clone();
    let mut fixed = step.parameters.clone();
    schema.retain(|field| {
        if fixed.get(&field.id).is_some_and(|v| {
            draft::runtime_binding(v).is_some() || draft::step_output_binding(v).is_some()
        }) {
            fixed.remove(&field.id);
            false
        } else {
            true
        }
    });
    validate_action_input(&schema, &serde_json::Value::Object(fixed))
        .with_context(|| format!("步骤 {} 的参数无效", step.id))
}

fn validate_action_input(inputs: &[ActionInput], values: &serde_json::Value) -> Result<()> {
    let parameters = values.as_object().context("参数必须是 JSON 对象")?;
    for input in inputs {
        input_validation::validate_field(input, parameters.get(&input.id))
            .with_context(|| format!("参数「{}」", input.label))?;
    }
    for key in parameters.keys() {
        if !inputs.iter().any(|input| input.id == *key) {
            bail!("包含动作未声明的参数：{}", key);
        }
    }
    Ok(())
}

fn validate_input_schema(inputs: &[ActionInput]) -> Result<()> {
    if inputs.len() > 64 {
        bail!("最多定义64个参数");
    }
    let mut input_ids = HashSet::new();
    for input in inputs {
        validate_input_definition(input).with_context(|| format!("参数「{}」", input.label))?;
        if !input_ids.insert(input.id.as_str()) {
            bail!("参数 ID 不能重复：{}", input.id);
        }
    }
    Ok(())
}

fn validate_input_definition(input: &ActionInput) -> Result<()> {
    validate_id(&input.id, "参数")?;
    if input.label.trim().is_empty() {
        bail!("参数名称不能为空");
    }
    if let Some(rules) = &input.validation {
        rules.check_schema(input.kind)?;
    }
    if matches!(input.kind, InputKind::Choice | InputKind::MultiChoice) {
        let choices: HashSet<_> = input
            .choices
            .iter()
            .map(|value| choice_options::choice_value(value))
            .collect();
        if input.choices.is_empty()
            || input.choices.len() > 64
            || input
                .choices
                .iter()
                .any(|value| choice_options::choice_value(value).is_empty() || value.len() > 256)
            || choices.len() != input.choices.len()
        {
            bail!("枚举参数必须声明不重复的非空选项：{}", input.label);
        }
    } else if input.kind == InputKind::File {
        if input.choices.len() > 64
            || input
                .choices
                .iter()
                .any(|value| value.trim().is_empty() || value.len() > 64)
        {
            bail!("文件扩展名筛选格式无效：{}", input.label);
        }
    } else if !input.choices.is_empty() {
        bail!("只有枚举或文件参数可以声明选项：{}", input.label);
    }
    if input
        .placeholder
        .as_ref()
        .is_some_and(|value| value.len() > 512)
    {
        bail!("文本输入提示不能超过512字节：{}", input.label);
    }
    if let Some(raw) = &input.default_value
        && (input.required || input.kind != InputKind::Number || !raw.trim().is_empty())
    {
        let value = action_input_default(input).context("参数默认值类型无效或不在选项中")?;
        input_validation::validate_field(input, Some(&value)).context("默认值无效")?;
    }
    Ok(())
}

pub fn validate_workflow(workflow: &Workflow, action_ids: &HashSet<&str>) -> Result<()> {
    if workflow.version.trim().is_empty()
        || workflow.version.len() > 80
        || workflow.version.chars().any(char::is_whitespace)
    {
        bail!("请输入有效的流程版本，例如 1.0.0");
    }
    validate_id(&workflow.id, "流程")?;
    if workflow.name.trim().is_empty() {
        bail!("流程名称不能为空");
    }
    if !(1..=64).contains(&workflow.parallelism) {
        bail!("流程并行度必须在 1 到 64 之间");
    }
    validate_input_schema(&workflow.runtime_inputs)?;
    let mut step_ids = HashSet::new();
    for step in &workflow.steps {
        validate_id(&step.id, "步骤")?;
        if !step_ids.insert(step.id.as_str()) {
            bail!("流程包含重复步骤 ID：{}", step.id);
        }
        if !action_ids.contains(step.action_id.as_str()) {
            bail!("流程引用了未提供的动作：{}", step.action_id);
        }
        if !step.action_version.is_empty()
            && (step.action_version.len() > 80
                || step.action_version.chars().any(char::is_whitespace))
        {
            bail!("步骤引用的动作版本格式无效：{}", step.action_version);
        }
        if let Some(step_parallelism) = step.parallelism
            && !(1..=64).contains(&step_parallelism)
        {
            bail!("步骤 {} 的并行度必须在 1 到 64 之间", step.id);
        }
    }
    Ok(())
}

pub(crate) fn validate_action(action: &CustomAction) -> Result<()> {
    validate_id(&action.id, "动作")?;
    if action.name.trim().is_empty() || action.version.trim().is_empty() {
        bail!("自定义动作需要名称和版本");
    }
    if action.code.len() > ACTION_SOURCE_LIMIT {
        bail!("自定义动作源码超过1 MiB：{}", action.name);
    }
    if !action.implementation_hash.is_empty() {
        let expected = implementation_digest(&action.code, &action.implementation);
        if !expected.eq_ignore_ascii_case(&action.implementation_hash) {
            bail!("动作实现哈希与定义不匹配：{}", action.name);
        }
    }
    validate_input_schema(&action.inputs)?;
    let mut output_ids = HashSet::new();
    for output in &action.outputs {
        validate_id(&output.id, "输出")?;
        if !output_ids.insert(output.id.as_str()) {
            bail!("动作输出 ID 不能重复：{}", action.name);
        }
    }
    let mut permissions = HashSet::new();
    if action
        .permissions
        .iter()
        .any(|permission| !permissions.insert(permission))
    {
        bail!("动作权限不能重复：{}", action.name);
    }
    Ok(())
}

fn validate_id(id: &str, kind: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        bail!("{kind} ID 格式无效：{id}");
    }
    Ok(())
}

pub fn builtin_action_ids() -> Vec<&'static str> {
    vec![
        DIRECTORY_SNAPSHOT_ACTION,
        "musicdesk.parse_playlist",
        "musicdesk.download_tracks",
        "musicdesk.auto_match",
        "musicdesk.filter_audio",
        "musicdesk.rename_file",
        "musicdesk.move_file",
        "musicdesk.copy_file",
        "musicdesk.run_program",
        "musicdesk.shutdown",
    ]
}

fn is_builtin_action_id(id: &str) -> bool {
    builtin_action_ids().contains(&id) || id == "musicdesk.match_tags"
}

pub(crate) fn is_supported_capability(cap: &str) -> bool {
    matches!(
        cap,
        "rename"
            | "copy"
            | "move"
            | "skip"
            | "directory_snapshot"
            | "parse_playlist"
            | "download_tracks"
            | "auto_match"
            | "filter_audio"
            | "run_program"
            | "shutdown"
            | "fs_scan"
            | "fs_read"
            | "fs_write"
            | "tags_read"
            | "tags_write"
            | "lyrics"
            | "cover"
            | "search"
            | "http"
            | "path"
    )
}

/// What the store actually does with this action, derived from its declaration
/// rather than from its id or a sample run.
fn missing_capability(action: &CustomAction) -> bool {
    action
        .required_capabilities
        .as_ref()
        .is_some_and(|items| items.iter().any(|item| !is_supported_capability(item)))
}

fn action_block_reason(action: &CustomAction) -> Option<&'static str> {
    use ActionImplementation::*;
    if matches!(action.implementation, Unsupported) {
        return Some("未接入执行器");
    }
    let (target_ok, capability) = match &action.implementation {
        DirectorySnapshot => (
            action.target == ActionTarget::Workflow,
            Some("directory_snapshot"),
        ),
        ParsePlaylist => (
            matches!(
                action.target,
                ActionTarget::Playlist | ActionTarget::Workflow
            ),
            Some("parse_playlist"),
        ),
        DownloadTracks => (
            matches!(
                action.target,
                ActionTarget::Playlist | ActionTarget::Workflow
            ),
            Some("download_tracks"),
        ),
        AutoMatch => (
            matches!(
                action.target,
                ActionTarget::AudioFile | ActionTarget::MusicLibrary
            ),
            Some("auto_match"),
        ),
        FilterAudio => (
            matches!(
                action.target,
                ActionTarget::AudioFile | ActionTarget::MusicLibrary
            ),
            Some("filter_audio"),
        ),
        RunProgram => (action.target == ActionTarget::System, Some("run_program")),
        PowerOperation => (action.target == ActionTarget::System, Some("shutdown")),
        Rename { .. } => (action.target == ActionTarget::AudioFile, Some("rename")),
        Move { .. } => (action.target == ActionTarget::AudioFile, Some("move")),
        Copy { .. } => (action.target == ActionTarget::AudioFile, Some("copy")),
        Script { .. } => (true, None),
        Unsupported => unreachable!(),
    };
    if !target_ok {
        return Some("不可执行 · 实现不支持此目标");
    }
    if missing_capability(action)
        || capability.is_some_and(|required| {
            action
                .required_capabilities
                .as_ref()
                .is_some_and(|items| !items.iter().any(|item| item == required))
        })
    {
        return Some("不可执行 · 缺少宿主能力");
    }
    None
}

fn action_execution_status(action: &CustomAction) -> &'static str {
    if let Some(reason) = action_block_reason(action) {
        return reason;
    }
    match action.implementation {
        ActionImplementation::Rename { .. } => "可执行 · 重命名",
        ActionImplementation::Move { .. } => "可执行 · 移动",
        ActionImplementation::Copy { .. } => "可执行 · 复制",
        ActionImplementation::DirectorySnapshot => "可执行 · 目录快照",
        ActionImplementation::ParsePlaylist => "可执行 · 歌单解析",
        ActionImplementation::DownloadTracks => "可执行 · 批量下载",
        ActionImplementation::AutoMatch => "可执行 · 自动匹配",
        ActionImplementation::FilterAudio => "可执行 · 条件过滤",
        ActionImplementation::RunProgram => "可执行 · 外部程序（需授权）",
        ActionImplementation::PowerOperation => "可执行 · 系统电源（需授权）",
        ActionImplementation::Script { .. } => "可执行 · 脚本",
        ActionImplementation::Unsupported => "未接入执行器",
    }
}

fn check_capability(action: &CustomAction, requested: &str) -> Result<()> {
    if let Some(items) = &action.required_capabilities {
        if let Some(missing) = items.iter().find(|item| !is_supported_capability(item)) {
            bail!("{} 缺少宿主能力：{}", action.name, missing);
        }
        if !items.iter().any(|item| item == requested) {
            bail!("{} 没有声明宿主能力：{}", action.name, requested);
        }
    }
    Ok(())
}

/// Substitutes `{param:id}` and `{input:id}` references; metadata variables
/// such as `{title}` are left for `expand_template`.
/// Digest of everything that defines behavior: the legacy source text plus the
/// declarative implementation. Editing either one invalidates the package hash.
pub(crate) fn implementation_digest(code: &str, implementation: &ActionImplementation) -> String {
    use sha2::{Digest, Sha256};
    let declaration = serde_json::to_string(implementation).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(code.as_bytes());
    hasher.update(b"\n--implementation--\n");
    hasher.update(declaration.as_bytes());
    hex::encode(hasher.finalize())
}
fn substitute_references(
    template: &str,
    values: &serde_json::Map<String, serde_json::Value>,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<String> {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            output.push_str(rest);
            return Ok(output);
        };
        let token = &after[..end];
        if let Some(id) = token.strip_prefix("param:") {
            let value = values
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("参数未提供：{id}"))?;
            output.push_str(&reference_text(value));
        } else if let Some(id) = token.strip_prefix("input:") {
            let value = flow_inputs
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("流程输入未提供：{id}"))?;
            output.push_str(&reference_text(value));
        } else {
            output.push_str(&rest[start..start + 1 + end + 1]);
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

fn reference_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Validates one instruction returned by a sandboxed script and turns it into
/// a host-side operation. The script never touches the disk itself.
fn script_instruction_target(current: &Path, value: &serde_json::Value) -> Result<(PathBuf, bool)> {
    let kind = value
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .context("脚本必须返回 { kind: rename|copy|move|skip }")?;
    match kind {
        "skip" => Ok((current.to_owned(), false)),
        "rename" => {
            let name = value
                .get("name")
                .and_then(serde_json::Value::as_str)
                .context("rename 指令缺少 name")?
                .trim()
                .trim_end_matches('.')
                .trim_end_matches(' ');
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            {
                bail!("脚本返回了无效文件名：{name}");
            }
            Ok((current.with_file_name(name), true))
        }
        "copy" | "move" => {
            let destination = value
                .get("destination")
                .and_then(serde_json::Value::as_str)
                .context("copy/move 指令缺少 destination")?;
            let destination = PathBuf::from(destination);
            if !destination.is_absolute() {
                bail!("脚本目标必须是绝对路径：{}", destination.display());
            }
            if destination
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
            {
                bail!("脚本目标不能包含 ..：{}", destination.display());
            }
            let file_name = current.file_name().context("当前文件没有文件名")?;
            Ok((destination.join(file_name), kind == "move"))
        }
        other => bail!("未知的脚本指令：{other}"),
    }
}

/// Runs the action script for one file in the sandbox, then applies the
/// instruction host-side (path checks happen in `script_instruction_target`).
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_script_value(
    action: &CustomAction,
    step: &WorkflowStep,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
    current: &Path,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
    value: &serde_json::Value,
) -> Result<(PathBuf, bool)> {
    let kind = value.get("kind").and_then(serde_json::Value::as_str);
    if matches!(kind, Some("noop" | "ok"))
        || (kind.is_none()
            && (value.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                || (!action.outputs.is_empty() && value.is_object())))
    {
        return Ok((current.to_owned(), false));
    }
    let kind = kind.context("脚本指令缺少 kind")?;
    check_capability(action, kind)?;
    if let Some(template) = value.get("template").and_then(serde_json::Value::as_str) {
        let mut instruction = step.clone();
        let template = substitute_references_deep(template, &step.parameters, flow_inputs)?;
        match kind {
            "rename" => {
                instruction
                    .parameters
                    .insert("pattern".into(), template.into());
                return rename_target(
                    current,
                    &instruction,
                    metadata,
                    duration_seconds,
                    size_bytes,
                );
            }
            "copy" | "move" => {
                instruction
                    .parameters
                    .insert("destination".into(), template.into());
                return directory_target(
                    current,
                    &instruction,
                    kind == "move",
                    metadata,
                    duration_seconds,
                    size_bytes,
                );
            }
            _ => bail!("该指令不支持模板：{kind}"),
        }
    }
    script_instruction_target(current, value)
}

#[allow(clippy::too_many_arguments)]
fn run_script_instruction(
    action: &CustomAction,
    step: &WorkflowStep,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
    current: &Path,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> Result<(PathBuf, bool)> {
    validate_step_parameters(step, action)?;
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
        "inputs": flow_inputs,
    });
    let (value, _logs) = run_action_sample(
        action,
        item,
        serde_json::Value::Object(step.parameters.clone()),
    )?;
    resolve_script_value(
        action,
        step,
        flow_inputs,
        current,
        metadata,
        duration_seconds,
        size_bytes,
        &value,
    )
}
/// Turns a stored step into the effective step for one file: the action's
/// declarative implementation decides which executor runs, and its template is
/// expanded with the step's parameter values (and the flow's run-time inputs).
pub(crate) fn resolve_step(
    step: &WorkflowStep,
    action: &CustomAction,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<WorkflowStep> {
    validate_step_parameters(step, action)?;
    let mut resolved = step.clone();
    match &action.implementation {
        ActionImplementation::Rename { .. } => check_capability(action, "rename")?,
        ActionImplementation::Move { .. } => check_capability(action, "move")?,
        ActionImplementation::Copy { .. } => check_capability(action, "copy")?,
        ActionImplementation::DirectorySnapshot => check_capability(action, "directory_snapshot")?,
        ActionImplementation::ParsePlaylist => check_capability(action, "parse_playlist")?,
        ActionImplementation::DownloadTracks => check_capability(action, "download_tracks")?,
        ActionImplementation::AutoMatch => check_capability(action, "auto_match")?,
        ActionImplementation::FilterAudio => check_capability(action, "filter_audio")?,
        ActionImplementation::RunProgram => check_capability(action, "run_program")?,
        ActionImplementation::PowerOperation => check_capability(action, "shutdown")?,
        _ => {}
    }
    for (key, value) in &step.parameters {
        if let Some(binding) = draft::runtime_binding(value) {
            if let Some(actual) = flow_inputs.get(binding) {
                resolved.parameters.insert(key.clone(), actual.clone());
            } else {
                resolved.parameters.remove(key);
            }
        } else if draft::step_output_binding(value).is_some() {
            resolved.parameters.remove(key);
        }
    }
    let mut validate_schema = action.inputs.clone();
    validate_schema.retain(|field| {
        step.parameters
            .get(&field.id)
            .and_then(draft::step_output_binding)
            .is_none()
    });
    validate_action_input(
        &validate_schema,
        &serde_json::Value::Object(resolved.parameters.clone()),
    )?;
    match &action.implementation {
        ActionImplementation::Unsupported => {
            bail!("动作「{}」未接入执行器（{}）", action.name, action.id)
        }
        ActionImplementation::Script { .. }
        | ActionImplementation::DirectorySnapshot
        | ActionImplementation::ParsePlaylist
        | ActionImplementation::DownloadTracks
        | ActionImplementation::AutoMatch
        | ActionImplementation::FilterAudio
        | ActionImplementation::RunProgram
        | ActionImplementation::PowerOperation => {
            // Handled directly by the pipeline/script executor.
            return Ok(resolved);
        }
        ActionImplementation::Rename { pattern } => {
            resolved.parameters.insert(
                "pattern".into(),
                serde_json::Value::String(substitute_references_deep(
                    pattern,
                    &resolved.parameters,
                    flow_inputs,
                )?),
            );
        }
        ActionImplementation::Move { destination } | ActionImplementation::Copy { destination } => {
            resolved.parameters.insert(
                "destination".into(),
                serde_json::Value::String(substitute_references_deep(
                    destination,
                    &resolved.parameters,
                    flow_inputs,
                )?),
            );
        }
    }
    Ok(resolved)
}

fn current_builtin_definition(id: &str) -> Option<CustomAction> {
    builtin_action_definition(id)
}

fn system_input(
    id: &str,
    label: &str,
    kind: InputKind,
    default: Option<&str>,
    required: bool,
) -> ActionInput {
    ActionInput {
        id: id.into(),
        label: label.into(),
        kind,
        required,
        advanced: false,
        default_value: default.map(str::to_owned),
        placeholder: None,
        choices: Vec::new(),
        validation: None,
    }
}

fn system_seconds_input(id: &str, label: &str, default: &str, min: u64, max: u64) -> ActionInput {
    ActionInput {
        advanced: true,
        validation: Some(input_validation::InputValidation {
            min: Some(min.into()),
            max: Some(max.into()),
            integer_only: true,
            ..Default::default()
        }),
        ..system_input(id, label, InputKind::Number, Some(default), false)
    }
}

fn builtin_action_definition(id: &str) -> Option<CustomAction> {
    let (name, description, target, inputs, permissions) = match id {
        DIRECTORY_SNAPSHOT_ACTION => (
            "目录快照",
            "递归读取目录内的音频文件，作为后续步骤的对象。",
            ActionTarget::Workflow,
            vec![ActionInput {
                id: "directory".into(),
                label: "来源目录".into(),
                kind: InputKind::Folder,
                required: true,
                advanced: false,
                default_value: None,
                placeholder: Some("选择目录，或绑定运行时目录输入".into()),
                validation: None,
                choices: Vec::new(),
            }],
            vec![ActionPermission::FileRead],
        ),
        "musicdesk.parse_playlist" => (
            "歌单链接解析",
            "解析网易云/QQ音乐歌单链接、本地 M3U 或纯文本 TXT 歌单（每行“歌名 - 歌手”），产出曲目列表供后续下载或匹配。",
            ActionTarget::Playlist,
            vec![
                ActionInput {
                    id: "url".into(),
                    label: "歌单链接或本地路径".into(),
                    kind: InputKind::Text,
                    required: true,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("粘贴网易云/QQ歌单链接，或填本地 .txt / .m3u 路径".into()),
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "limit".into(),
                    label: "最多解析曲目数".into(),
                    kind: InputKind::Number,
                    required: false,
                    advanced: true,
                    default_value: Some("50".into()),
                    placeholder: Some("例如 50".into()),
                    validation: None,
                    choices: Vec::new(),
                },
            ],
            vec![ActionPermission::Network],
        ),
        "musicdesk.download_tracks" => (
            "批量下载曲目",
            "多线程并发下载上游歌单/曲目，自动映射各平台原生音质，支持降级回退与按目标文件大小选版。",
            ActionTarget::Workflow,
            vec![
                ActionInput {
                    id: "tracks".into(),
                    label: "曲目列表（JSON）".into(),
                    kind: InputKind::Json,
                    required: false,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("自动接入上游「歌单链接解析」输出".into()),
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "output_dir".into(),
                    label: "下载目录".into(),
                    kind: InputKind::Folder,
                    required: true,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("选择保存目录".into()),
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "quality".into(),
                    label: "目标音质".into(),
                    kind: InputKind::Choice,
                    required: true,
                    advanced: false,
                    default_value: Some("lossless".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "lossless=无损品质 (FLAC)".into(),
                        "hires=Hi-Res 高解析".into(),
                        "jymaster=臻品母带 (Master)".into(),
                        "320k=极高音质 (320kbps)".into(),
                        "128k=标准音质 (128kbps)".into(),
                        "jyeffect=高清环绕声".into(),
                        "sky=沉浸环绕声".into(),
                    ],
                },
                ActionInput {
                    id: "folder_mode".into(),
                    label: "归档方式".into(),
                    kind: InputKind::Choice,
                    required: false,
                    advanced: true,
                    default_value: Some("inherit".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "inherit=跟随下载设置".into(),
                        "by_playlist=按歌单名建子目录".into(),
                        "by_artist=按歌手分目录".into(),
                        "by_artist_album=按歌手/专辑分目录".into(),
                        "flat=平铺到保存目录".into(),
                    ],
                },
                ActionInput {
                    id: "platform".into(),
                    label: "下载来源".into(),
                    kind: InputKind::Text,
                    required: false,
                    advanced: true,
                    default_value: Some("auto".into()),
                    placeholder: Some("auto、netease、qq、kugou 或插件/子音源 ID".into()),
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "filename_template".into(),
                    label: "文件名模板".into(),
                    kind: InputKind::Text,
                    required: false,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("留空使用下载设置".into()),
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "connections".into(),
                    label: "单曲连接数（1–16）".into(),
                    kind: InputKind::Number,
                    required: false,
                    advanced: true,
                    default_value: Some(String::new()),
                    placeholder: Some("留空使用下载设置".into()),
                    validation: Some(input_validation::InputValidation {
                        min: Some(1u64.into()),
                        max: Some(16u64.into()),
                        ..Default::default()
                    }),
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "allow_downgrade".into(),
                    label: "不可用时自动降档".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("true".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "skip_existing".into(),
                    label: "跳过已存在文件".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("true".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "export_m3u8".into(),
                    label: "同步生成 M3U8 播放列表".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("false".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "target_size_mb".into(),
                    label: "按目标大小选版（MB，0=关闭）".into(),
                    kind: InputKind::Number,
                    required: false,
                    advanced: true,
                    default_value: Some("0".into()),
                    placeholder: Some("例如 50（留 0 按音质下载）".into()),
                    validation: Some(input_validation::InputValidation {
                        min: Some(0u64.into()),
                        max: Some(2048u64.into()),
                        ..Default::default()
                    }),
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "size_tolerance_mb".into(),
                    label: "大小容差（±MB）".into(),
                    kind: InputKind::Number,
                    required: false,
                    advanced: true,
                    default_value: Some("10".into()),
                    placeholder: Some("例如 10".into()),
                    validation: Some(input_validation::InputValidation {
                        min: Some(1u64.into()),
                        max: Some(500u64.into()),
                        ..Default::default()
                    }),
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "skip_if_out_of_range".into(),
                    label: "全部超出大小范围时跳过".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("false".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "max_probe_downloads".into(),
                    label: "大小未知时最多试下载次数".into(),
                    kind: InputKind::Number,
                    required: false,
                    advanced: true,
                    default_value: Some("2".into()),
                    placeholder: Some("0–5".into()),
                    validation: Some(input_validation::InputValidation {
                        min: Some(0u64.into()),
                        max: Some(5u64.into()),
                        integer_only: true,
                        ..Default::default()
                    }),
                    choices: Vec::new(),
                },
            ],
            vec![ActionPermission::Network, ActionPermission::FileWrite],
        ),
        "musicdesk.auto_match" | "musicdesk.match_tags" => (
            "自动匹配标签/歌词/封面",
            "为音频文件自动搜索并补全标签、歌词与封面，遵守字段覆盖策略。",
            ActionTarget::AudioFile,
            vec![
                ActionInput {
                    id: "scope".into(),
                    label: "匹配范围".into(),
                    kind: InputKind::Choice,
                    required: true,
                    advanced: false,
                    default_value: Some("all".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "all=全部（标签 + 歌词 + 封面）".into(),
                        "tags_only=仅标签信息".into(),
                        "lyrics_only=仅歌词".into(),
                        "cover_only=仅封面".into(),
                    ],
                },
                ActionInput {
                    id: "overwrite".into(),
                    label: "写入策略".into(),
                    kind: InputKind::Choice,
                    required: true,
                    advanced: true,
                    default_value: Some("blank_only".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "blank_only=仅补全空白字段".into(),
                        "overwrite_all=覆盖全部已有字段".into(),
                    ],
                },
                ActionInput {
                    id: "embed_lyrics".into(),
                    label: "内嵌歌词".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("true".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
                ActionInput {
                    id: "save_lrc".into(),
                    label: "保存 LRC 文件".into(),
                    kind: InputKind::Boolean,
                    required: false,
                    advanced: true,
                    default_value: Some("false".into()),
                    placeholder: None,
                    validation: None,
                    choices: Vec::new(),
                },
            ],
            vec![
                ActionPermission::Network,
                ActionPermission::MetadataRead,
                ActionPermission::MetadataWrite,
            ],
        ),
        "musicdesk.filter_audio" => (
            "按条件过滤音频",
            "根据标签、格式或时长筛选音频对象，仅保留符合条件的文件进入下一步。",
            ActionTarget::AudioFile,
            vec![
                ActionInput {
                    id: "field".into(),
                    label: "判断字段".into(),
                    kind: InputKind::Choice,
                    required: true,
                    advanced: false,
                    default_value: Some("artist".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "artist".into(),
                        "album".into(),
                        "title".into(),
                        "genre".into(),
                        "year".into(),
                        "extension".into(),
                        "duration_seconds".into(),
                        "size_mb".into(),
                        "has_cover".into(),
                        "has_lyrics".into(),
                        "missing_tags".into(),
                    ],
                },
                ActionInput {
                    id: "operator".into(),
                    label: "匹配条件".into(),
                    kind: InputKind::Choice,
                    required: true,
                    advanced: false,
                    default_value: Some("contains".into()),
                    placeholder: None,
                    validation: None,
                    choices: vec![
                        "contains".into(),
                        "equals".into(),
                        "not_empty".into(),
                        "empty".into(),
                        "gt".into(),
                        "gte".into(),
                        "lt".into(),
                        "lte".into(),
                    ],
                },
                ActionInput {
                    id: "value".into(),
                    label: "比较值".into(),
                    kind: InputKind::Text,
                    required: false,
                    advanced: false,
                    default_value: None,
                    placeholder: Some("例如 FLAC / 180 / 周杰伦".into()),
                    validation: None,
                    choices: Vec::new(),
                },
            ],
            vec![ActionPermission::MetadataRead],
        ),
        "musicdesk.rename_file" => (
            "重命名文件",
            "根据音频标签和文件属性生成新文件名。",
            ActionTarget::AudioFile,
            vec![ActionInput {
                id: "pattern".into(),
                label: "文件名模板".into(),
                kind: InputKind::Text,
                required: true,
                advanced: false,
                default_value: Some("{title}-{artist}.{ext}".into()),
                placeholder: Some("例如 {artist}/{title}.{ext}".into()),
                validation: None,
                choices: Vec::new(),
            }],
            vec![ActionPermission::MetadataRead, ActionPermission::FileWrite],
        ),
        "musicdesk.move_file" | "musicdesk.copy_file" => (
            if id == "musicdesk.move_file" {
                "移动到目录"
            } else {
                "复制到目录"
            },
            "根据模板生成目标目录，并拒绝覆盖已有文件。",
            ActionTarget::AudioFile,
            vec![ActionInput {
                id: "destination".into(),
                label: "目标目录模板".into(),
                kind: InputKind::Folder,
                required: false,
                advanced: false,
                default_value: None,
                placeholder: Some("例如 {album_artist}/{album}".into()),
                validation: None,
                choices: Vec::new(),
            }],
            vec![
                ActionPermission::MetadataRead,
                ActionPermission::FileRead,
                ActionPermission::FileWrite,
            ],
        ),
        "musicdesk.run_program" => (
            "运行外部程序",
            "审查后启动一个外部程序，捕获退出码和标准输出。",
            ActionTarget::System,
            vec![
                system_input("program", "程序路径或命令", InputKind::Text, None, true),
                ActionInput {
                    advanced: true,
                    ..system_input(
                        "args",
                        "参数（文本或 JSON 字符串数组）",
                        InputKind::Arguments,
                        Some("[]"),
                        false,
                    )
                },
                ActionInput {
                    advanced: true,
                    placeholder: Some("留空使用当前工作目录".into()),
                    ..system_input(
                        "working_dir",
                        "工作目录",
                        InputKind::Folder,
                        Some(""),
                        false,
                    )
                },
                system_seconds_input(
                    "timeout_seconds",
                    "超时秒数",
                    "30",
                    1,
                    system_actions::PROGRAM_TIMEOUT_MAX,
                ),
            ],
            vec![ActionPermission::ExternalProgram],
        ),
        "musicdesk.shutdown" => (
            "系统电源操作",
            "审查后安排关机、重启、睡眠或注销。",
            ActionTarget::System,
            vec![
                ActionInput {
                    choices: ["shutdown", "reboot", "sleep", "logoff"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                    ..system_input(
                        "mode",
                        "电源模式",
                        InputKind::Choice,
                        Some("shutdown"),
                        false,
                    )
                },
                system_seconds_input("delay_seconds", "延时秒数", "60", 10, 86_400),
            ],
            vec![ActionPermission::SystemControl],
        ),
        _ => return None,
    };
    let code = "// 原生宿主能力动作，由工作台引擎直接执行".to_string();
    let implementation = match id {
        DIRECTORY_SNAPSHOT_ACTION => ActionImplementation::DirectorySnapshot,
        "musicdesk.parse_playlist" => ActionImplementation::ParsePlaylist,
        "musicdesk.download_tracks" => ActionImplementation::DownloadTracks,
        "musicdesk.auto_match" | "musicdesk.match_tags" => ActionImplementation::AutoMatch,
        "musicdesk.filter_audio" => ActionImplementation::FilterAudio,
        "musicdesk.run_program" => ActionImplementation::RunProgram,
        "musicdesk.shutdown" => ActionImplementation::PowerOperation,
        "musicdesk.rename_file" => ActionImplementation::Rename {
            pattern: "{param:pattern}".into(),
        },
        "musicdesk.move_file" => ActionImplementation::Move {
            destination: "{param:destination}".into(),
        },
        "musicdesk.copy_file" => ActionImplementation::Copy {
            destination: "{param:destination}".into(),
        },
        _ => ActionImplementation::Unsupported,
    };
    let capability = match id {
        DIRECTORY_SNAPSHOT_ACTION => Some("directory_snapshot"),
        "musicdesk.parse_playlist" => Some("parse_playlist"),
        "musicdesk.download_tracks" => Some("download_tracks"),
        "musicdesk.auto_match" | "musicdesk.match_tags" => Some("auto_match"),
        "musicdesk.filter_audio" => Some("filter_audio"),
        "musicdesk.run_program" => Some("run_program"),
        "musicdesk.shutdown" => Some("shutdown"),
        "musicdesk.rename_file" => Some("rename"),
        "musicdesk.move_file" => Some("move"),
        "musicdesk.copy_file" => Some("copy"),
        _ => None,
    };
    Some(CustomAction {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        description: description.into(),
        group: String::new(),
        target,
        license: "MIT".into(),
        category: if matches!(target, ActionTarget::System) {
            ActionCategory::GlobalAction
        } else {
            ActionCategory::ObjectAction
        },
        inputs,
        outputs: match id {
            DIRECTORY_SNAPSHOT_ACTION => vec![ActionOutput {
                id: "files".into(),
                kind: InputKind::Json,
            }],
            "musicdesk.parse_playlist" => vec![ActionOutput {
                id: "tracks".into(),
                kind: InputKind::Json,
            }],
            "musicdesk.download_tracks" => vec![ActionOutput {
                id: "files".into(),
                kind: InputKind::Json,
            }],
            "musicdesk.filter_audio" => vec![ActionOutput {
                id: "files".into(),
                kind: InputKind::Json,
            }],
            "musicdesk.run_program" => vec![
                ActionOutput {
                    id: "exit_code".into(),
                    kind: InputKind::Number,
                },
                ActionOutput {
                    id: "stdout".into(),
                    kind: InputKind::Text,
                },
                ActionOutput {
                    id: "stderr".into(),
                    kind: InputKind::Text,
                },
            ],
            "musicdesk.auto_match"
            | "musicdesk.match_tags"
            | "musicdesk.rename_file"
            | "musicdesk.move_file"
            | "musicdesk.copy_file" => vec![ActionOutput {
                id: "file".into(),
                kind: InputKind::File,
            }],
            _ => Vec::new(),
        },
        output_labels: match id {
            DIRECTORY_SNAPSHOT_ACTION => [("files".into(), "音频文件列表".into())]
                .into_iter()
                .collect(),
            "musicdesk.parse_playlist" => {
                [("tracks".into(), "曲目列表".into())].into_iter().collect()
            }
            "musicdesk.download_tracks" => [("files".into(), "已下载音频列表".into())]
                .into_iter()
                .collect(),
            "musicdesk.filter_audio" => [("files".into(), "筛选后音频".into())]
                .into_iter()
                .collect(),
            "musicdesk.auto_match" | "musicdesk.match_tags" => {
                [("file".into(), "已匹配音频".into())].into_iter().collect()
            }
            "musicdesk.rename_file" | "musicdesk.move_file" | "musicdesk.copy_file" => {
                [("file".into(), "输出文件".into())].into_iter().collect()
            }
            _ => BTreeMap::new(),
        },
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::SerializeByResource,
        idempotent: false,
        error_policy: ErrorPolicy::Stop,
        permissions,
        required_capabilities: capability.map(|c| vec![c.into()]),
        implementation_hash: implementation_digest(&code, &implementation),
        code,
        implementation,
    })
}

pub fn state_path() -> PathBuf {
    if let Some(test_directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR") {
        return PathBuf::from(test_directory).join("workbench.json");
    }
    directories::ProjectDirs::from("com", "MusicDesk", "MusicDesk")
        .map(|dirs| dirs.data_local_dir().join("workbench.json"))
        .unwrap_or_else(|| PathBuf::from("workbench.json"))
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("md-{stamp:x}-{seq:x}")
}

#[cfg(test)]
mod tests {
    use super::{
        ActionInput, ActionTarget, CustomAction, ExecutionReport, InputKind, PreviewRow,
        WorkbenchDisplayRow, Workflow, WorkflowBundle, WorkflowStep, append_run_log, build_plan,
        directory_target, execute_workflow, new_id, preview_workflow, rename_target, reorder_item,
        sticky_workbench_group, validate_workflow,
    };
    use std::{
        collections::{BTreeMap, HashSet},
        fs,
        path::{Path, PathBuf},
    };

    fn builtin_actions() -> Vec<CustomAction> {
        super::builtin_action_ids()
            .into_iter()
            .filter_map(super::builtin_action_definition)
            .collect()
    }

    fn sample() -> (Workflow, CustomAction) {
        let action = CustomAction {
            id: "user.organize_by_year".into(),
            name: "按年份归档".into(),
            version: "1.0.0".into(),
            description: "根据元数据移动文件".into(),
            group: String::new(),
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            category: super::ActionCategory::ObjectAction,
            inputs: vec![ActionInput {
                id: "root".into(),
                label: "目标目录".into(),
                kind: InputKind::Folder,
                required: true,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            }],
            outputs: Vec::new(),
            output_labels: BTreeMap::new(),
            resource_scope: super::ResourceScope::PerFile,
            concurrency_policy: super::ConcurrencyPolicy::SerializeByResource,
            idempotent: false,
            error_policy: super::ErrorPolicy::Stop,
            permissions: vec![super::ActionPermission::FileWrite],
            required_capabilities: None,
            implementation_hash: String::new(),
            code: String::new(),
            implementation: super::ActionImplementation::Move {
                destination: "{param:root}".into(),
            },
        };
        let workflow = Workflow {
            id: "weekly-cleanup".into(),
            name: "每周整理".into(),
            parallelism: 4,
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                parameters: [("root".into(), "C:/Music".into())].into_iter().collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        (workflow, action)
    }

    #[test]
    fn workflow_bundle_roundtrips_referenced_custom_actions_only() {
        let (workflow, action) = sample();
        let unrelated = CustomAction {
            id: "user.unused".into(),
            name: "未使用".into(),
            version: "1".into(),
            description: String::new(),
            group: String::new(),
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            inputs: Vec::new(),
            category: super::ActionCategory::ObjectAction,
            outputs: Vec::new(),
            output_labels: BTreeMap::new(),
            resource_scope: super::ResourceScope::PerFile,
            concurrency_policy: super::ConcurrencyPolicy::ParallelSafe,
            idempotent: false,
            error_policy: super::ErrorPolicy::Stop,
            permissions: Vec::new(),
            required_capabilities: None,
            implementation_hash: String::new(),
            code: String::new(),
            implementation: super::ActionImplementation::Unsupported,
        };
        let bundle =
            WorkflowBundle::from_workflow(&workflow, &[action.clone(), unrelated]).unwrap();
        assert_eq!(bundle.custom_actions, vec![action]);
        assert_eq!(
            WorkflowBundle::decode(&bundle.encode().unwrap()).unwrap(),
            bundle
        );
    }

    #[test]
    fn flow_import_requires_force_for_equal_versions_and_upgrades_in_place() {
        let (workflow, action) = sample();
        let mut bundle =
            WorkflowBundle::from_workflow(&workflow, std::slice::from_ref(&action)).unwrap();
        let original_flows = bundle.workflows.clone();
        let mut state = super::WorkbenchState::default();
        state
            .install_imported_bundle(bundle.clone(), false)
            .unwrap();
        assert!(state.flow_import_conflicts(&bundle).is_empty());
        bundle.workflows[0].name = "updated".into();
        bundle.custom_actions[0].description = "updated".into();
        assert_eq!(state.flow_import_conflicts(&bundle).len(), 2);
        assert!(
            state
                .install_imported_bundle(bundle.clone(), false)
                .is_err()
        );
        assert_eq!(state.workflows, original_flows);
        state.install_imported_bundle(bundle.clone(), true).unwrap();
        assert_eq!(state.workflows, bundle.workflows);
        assert_eq!(state.custom_actions, bundle.custom_actions);
        bundle.workflows[0].version = "2.0.0".into();
        bundle.workflows[0].name = "new version".into();
        state
            .install_imported_bundle(bundle.clone(), false)
            .unwrap();
        assert_eq!(state.workflows, bundle.workflows);
        assert_eq!(state.workflows[0].id, workflow.id);
    }

    #[test]
    fn workflow_bundle_rejects_missing_actions_duplicate_steps_and_bad_parallelism() {
        let (mut workflow, action) = sample();
        let ids = ["user.organize_by_year"].into_iter().collect();
        assert!(validate_workflow(&workflow, &ids).is_ok());
        workflow.steps[0].action_id = "missing.action".into();
        assert!(validate_workflow(&workflow, &ids).is_err());
        workflow.steps[0].action_id = action.id.clone();
        workflow.steps.push(workflow.steps[0].clone());
        assert!(validate_workflow(&workflow, &ids).is_err());
        workflow.steps.pop();
        workflow.parallelism = 64;
        workflow.steps[0].parallelism = Some(64);
        assert!(validate_workflow(&workflow, &ids).is_ok());
        workflow.steps[0].parallelism = Some(65);
        assert!(validate_workflow(&workflow, &ids).is_err());
        workflow.steps[0].parallelism = None;
        workflow.parallelism = 65;
        assert!(validate_workflow(&workflow, &ids).is_err());
    }

    #[test]
    fn v1_workflow_and_action_json_migrate_with_model_defaults() {
        let legacy = r#"{
            "format_version": 1,
            "workflows": [{
                "id": "legacy-flow", "name": "旧流程", "parallelism": 2,
                "enabled": false,
                "steps": [{ "id": "legacy-step", "action_id": "user.legacy", "enabled": true,
                    "parameters": {}, "on_error": "stop" }]
            }],
            "custom_actions": [{
                "id": "user.legacy", "name": "旧动作", "version": "1.0.0",
                "description": "", "inputs": [], "code": "run()"
            }]
        }"#;
        let bundle = WorkflowBundle::decode(legacy.as_bytes()).unwrap();
        assert_eq!(bundle.workflows[0].steps[0].action_version, "");
        assert_eq!(
            bundle.custom_actions[0].category,
            super::ActionCategory::ObjectAction
        );
        assert_eq!(
            bundle.custom_actions[0].resource_scope,
            super::ResourceScope::PerFile
        );
        assert_eq!(
            bundle.custom_actions[0].concurrency_policy,
            super::ConcurrencyPolicy::ParallelSafe
        );
        assert!(bundle.custom_actions[0].implementation_hash.is_empty());
    }

    #[test]
    fn action_hash_rejects_code_changed_after_hashing() {
        let (_, mut action) = sample();
        action.implementation_hash =
            super::implementation_digest(&action.code, &action.implementation);
        super::validate_action(&action).unwrap();
        action.code.push_str("\nchanged");
        assert!(super::validate_action(&action).is_err());
    }

    #[test]
    fn isolated_action_sample_runs_async_and_exposes_no_node_globals() {
        let request = super::ActionWorkerRequest {
            code: r#"async function run(ctx, item, input) {
                ctx.log("info", "sample");
                return { total: item.base + input.add, process: typeof process };
            }"#
            .into(),
            item: serde_json::json!({ "base": 2 }),
            items: Vec::new(),
            input: serde_json::json!({ "add": 5 }),
            dry_run: true,
            syntax_only: false,
            policy: Default::default(),
        };
        let (value, logs) = super::evaluate_action_code(request).unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "total": 7, "process": "undefined" })
        );
        assert_eq!(logs, vec!["info: sample"]);
    }

    #[test]
    fn action_sample_rejects_missing_and_undeclared_outputs() {
        assert!(
            super::validate_action_output(
                &[super::ActionOutput {
                    id: "title".into(),
                    kind: InputKind::Text
                }],
                &serde_json::json!({})
            )
            .is_err()
        );
        assert!(
            super::validate_action_output(
                &[super::ActionOutput {
                    id: "title".into(),
                    kind: InputKind::Text
                }],
                &serde_json::json!({"title":"ok", "extra":true})
            )
            .is_err()
        );
        super::validate_action_output(
            &[super::ActionOutput {
                id: "title".into(),
                kind: InputKind::Text,
            }],
            &serde_json::json!({"title":"ok"}),
        )
        .unwrap();
    }

    #[test]
    fn action_package_roundtrips_definition_and_source() {
        let (_, action) = sample();
        let bytes = super::encode_action_package(&action).unwrap();
        assert_eq!(super::decode_action_package(&bytes).unwrap(), action);
        assert!(super::decode_action_package(b"not a zip").is_err());
        let mut unlicensed = action;
        unlicensed.license.clear();
        assert!(super::encode_action_package(&unlicensed).is_err());
    }

    #[test]
    fn builtin_actions_are_described_and_cannot_be_replaced_by_packages() {
        let ids = super::builtin_action_ids();
        let definitions = ids
            .iter()
            .map(|id| super::builtin_action_definition(id).unwrap())
            .collect::<Vec<_>>();
        assert!(
            definitions
                .iter()
                .any(|action| action.implementation
                    == super::ActionImplementation::DirectorySnapshot)
        );
        assert!(definitions.iter().all(|action| !action.name.is_empty()));

        let mut replacement = definitions
            .into_iter()
            .find(|action| action.id == "musicdesk.rename_file")
            .unwrap();
        replacement.code = "export async function run() { return {}; }".into();
        replacement.implementation_hash.clear();
        let package = super::encode_action_package(&replacement).unwrap();
        assert!(super::decode_action_package(&package).is_err());
    }

    #[test]
    fn action_library_status_distinguishes_executable_and_sample_only_actions() {
        assert_eq!(super::action_execution_status(&sample().1), "可执行 · 移动");
        assert_eq!(
            super::action_execution_status(
                &super::builtin_action_definition("musicdesk.rename_file").unwrap()
            ),
            "可执行 · 重命名"
        );
        assert_eq!(
            super::action_execution_status(
                &super::builtin_action_definition("musicdesk.run_program").unwrap()
            ),
            "可执行 · 外部程序（需授权）"
        );
        assert_eq!(
            super::action_execution_status(
                &super::builtin_action_definition("musicdesk.shutdown")
                    .unwrap_or_else(|| sample().1)
            ),
            "可执行 · 系统电源（需授权）"
        );
    }

    #[test]
    fn source_check_compiles_without_executing_top_level_code() {
        super::check_action_syntax("throw new Error('must not execute'); function run() {}")
            .unwrap();
        assert!(super::check_action_syntax("function run( {").is_err());
    }

    #[test]
    fn workflow_bundle_checks_pinned_action_version_and_typed_parameters() {
        let (workflow, action) = sample();
        let mut bundle =
            WorkflowBundle::from_workflow(&workflow, std::slice::from_ref(&action)).unwrap();
        bundle.workflows[0].steps[0].action_id = "missing.action".into();
        assert!(bundle.validate().is_err());
        bundle.workflows[0].steps[0].action_id = action.id.clone();
        bundle.workflows[0].steps[0].parameters.clear();
        assert!(bundle.validate().is_err());
        bundle.workflows[0].steps[0]
            .parameters
            .insert("root".into(), 3.into());
        assert!(bundle.validate().is_err());
    }

    #[test]
    fn runtime_inputs_are_validated_and_flows_default_to_needing_files() {
        let mut flow = Workflow::default();
        assert!(flow.requires_files);
        assert!(flow.runtime_inputs.is_empty());
        let ids: HashSet<&str> = ["musicdesk.rename_file"].into_iter().collect();
        flow.steps = vec![WorkflowStep {
            action_id: "musicdesk.rename_file".into(),
            parameters: [("pattern".into(), "{title}.{ext}".into())]
                .into_iter()
                .collect(),
            ..Default::default()
        }];
        validate_workflow(&flow, &ids).unwrap();

        flow.runtime_inputs = vec![
            ActionInput {
                id: "suffix".into(),
                label: "后缀".into(),
                kind: InputKind::Text,
                required: false,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            },
            ActionInput {
                id: "suffix".into(),
                label: "重复".into(),
                kind: InputKind::Text,
                required: false,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            },
        ];
        assert!(validate_workflow(&flow, &ids).is_err());
        flow.runtime_inputs[1].id = "extra".into();
        flow.runtime_inputs[1].kind = InputKind::Choice;
        assert!(validate_workflow(&flow, &ids).is_err());
        flow.runtime_inputs[1].choices = vec!["a".into(), "b".into()];
        validate_workflow(&flow, &ids).unwrap();
    }
    #[test]
    fn step_insertions_clamp_to_selected_boundaries_or_append() {
        assert_eq!(super::step_insertion_index(3, Some(1)), 1);
        assert_eq!(super::step_insertion_index(3, Some(3)), 3);
        assert_eq!(super::step_insertion_index(3, None), 3);
        assert_eq!(super::step_insertion_index(0, Some(8)), 0);
    }

    #[test]
    fn new_steps_use_the_published_builtin_revision_and_its_parameter_defaults() {
        let mut state = super::WorkbenchState::default();
        let mut revised = super::current_builtin_definition("musicdesk.rename_file").unwrap();
        revised.version = "2.0.1".into();
        revised.name = "统一标题文件名".into();
        revised.inputs[0].default_value = Some("{title} - {artist}.{ext}".into());
        state.install_revision(revised, true).unwrap();

        let catalog = state.action_library_items();
        let selected = catalog
            .iter()
            .find(|entry| entry.name == "统一标题文件名")
            .unwrap();
        assert!(super::action_block_reason(selected).is_none());
        let step = super::step_from_action(selected);
        assert_eq!(step.action_id, "musicdesk.rename_file");
        assert_eq!(step.action_version, "2.0.1");
        assert_eq!(step.parameters["pattern"], "{title} - {artist}.{ext}");

        let mut newer = selected.clone();
        newer.version = "2.0.2".into();
        newer.implementation = super::ActionImplementation::Unsupported;
        state.install_revision(newer, true).unwrap();
        let heads = state.action_library_items();
        let latest = heads
            .iter()
            .find(|entry| entry.id == step.action_id)
            .unwrap();
        assert!(super::action_block_reason(latest).is_some());
        assert_eq!(
            super::resolve_action(&step, &state.revisions())
                .unwrap()
                .version,
            "2.0.2"
        );
    }

    #[test]
    fn workflow_and_step_reordering_move_to_the_dropped_row() {
        let mut items = vec!["a", "b", "c"];
        assert!(reorder_item(&mut items, 0, 2));
        assert_eq!(items, ["b", "c", "a"]);
        assert!(reorder_item(&mut items, 2, 0));
        assert_eq!(items, ["a", "b", "c"]);
        assert!(!reorder_item(&mut items, 1, 1));
        assert!(!reorder_item(&mut items, 3, 0));
    }

    #[test]
    fn workbench_sticky_group_tracks_and_yields_to_the_next_folder() {
        let rows = vec![
            WorkbenchDisplayRow::Group("one".into(), "第一组".into(), 2),
            WorkbenchDisplayRow::Asset(PathBuf::from("one/a.mp3"), "a.mp3".into()),
            WorkbenchDisplayRow::Asset(PathBuf::from("one/b.mp3"), "b.mp3".into()),
            WorkbenchDisplayRow::Group("two".into(), "第二组".into(), 1),
            WorkbenchDisplayRow::Asset(PathBuf::from("two/c.mp3"), "c.mp3".into()),
        ];
        assert_eq!(sticky_workbench_group(&rows, 40.).unwrap().1, "第一组");
        assert_eq!(sticky_workbench_group(&rows, 80.).unwrap().3, 0.);
        assert_eq!(sticky_workbench_group(&rows, 90.).unwrap().3, -10.);
        assert!(sticky_workbench_group(&rows, 120.).is_none());
        assert_eq!(sticky_workbench_group(&rows, 160.).unwrap().1, "第二组");
    }

    #[test]
    fn workbench_sticky_group_is_hidden_while_the_natural_header_is_visible() {
        let rows = [
            WorkbenchDisplayRow::Group("manual".into(), "手动导入".into(), 1),
            WorkbenchDisplayRow::Asset(PathBuf::from("track.mp3"), "manual".into()),
        ];
        for offset in [-1., 0., 1., super::WORKBENCH_GROUP_ROW_HEIGHT - 1.] {
            assert!(sticky_workbench_group(&rows, offset).is_none());
        }
        assert_eq!(
            sticky_workbench_group(&rows, super::WORKBENCH_GROUP_ROW_HEIGHT)
                .unwrap()
                .1,
            "手动导入"
        );
    }

    #[test]
    fn import_and_preview_agree_on_target_and_input_contracts() {
        let mut action = sample().1;
        action.target = ActionTarget::MusicLibrary;
        assert!(super::action_block_reason(&action).is_some());
        let preview = super::draft::action_sample_plan(&action, &Default::default());
        assert!(preview.rows[0].error.as_ref().unwrap().contains("目标"));

        let mut flow = super::Workflow::default();
        let field = &mut action.inputs[0];
        field.kind = InputKind::MultiChoice;
        field.choices = vec!["A".into(), "B".into()];
        field.default_value = Some("A|C".into());
        flow.runtime_inputs.push(field.clone());
        assert!(super::validate_workflow(&flow, &Default::default()).is_err());
        flow.runtime_inputs[0].default_value = Some("A|B".into());
        assert!(super::validate_workflow(&flow, &Default::default()).is_ok());
    }

    #[test]
    fn runtime_inputs_preserve_absent_numbers_and_multichoice_defaults() {
        let mut field = sample().1.inputs.remove(0);
        field.kind = InputKind::Number;
        field.default_value = None;
        assert_eq!(super::configured_field_value(&field, "").unwrap(), None);
        assert_eq!(
            super::configured_field_value(&field, "0").unwrap(),
            Some(serde_json::json!(0))
        );
        assert!(super::configured_field_value(&field, "inf").is_err());
        field.kind = InputKind::MultiChoice;
        field.choices = vec!["A, B".into(), "C".into()];
        field.default_value = Some("A, B|C".into());
        let text = super::value_to_input_text(&super::action_input_default(&field).unwrap());
        assert_eq!(
            super::configured_field_value(&field, &text).unwrap(),
            Some(serde_json::json!(["A, B", "C"]))
        );
    }

    #[test]
    fn legacy_inputs_omit_advanced_when_serialized() {
        let legacy = serde_json::json!({
            "id": "limit", "label": "数量", "kind": "number", "required": false,
            "default_value": "50", "placeholder": null, "choices": []
        });
        let input: ActionInput = serde_json::from_value(legacy.clone()).unwrap();
        assert!(!input.advanced);
        assert_eq!(serde_json::to_value(input).unwrap(), legacy);
    }

    #[test]
    fn advanced_inputs_roundtrip_through_workflow_bundle() {
        let (mut workflow, mut action) = sample();
        action.inputs[0].advanced = true;
        action.inputs[0].default_value = Some("C:/Music".into());
        workflow.runtime_inputs = action.inputs.clone();
        let bundle = WorkflowBundle::from_workflow(&workflow, &[action]).unwrap();
        let decoded = WorkflowBundle::decode(&bundle.encode().unwrap()).unwrap();
        assert!(decoded.custom_actions[0].inputs[0].advanced);
        assert!(decoded.workflows[0].runtime_inputs[0].advanced);
        assert_eq!(decoded, bundle);
    }

    #[test]
    fn required_inputs_without_defaults_stay_in_general_configuration() {
        let mut input = text_input("directory", "目录");
        input.advanced = true;
        assert!(!super::is_advanced_input(&input));
        input.default_value = Some(" \t".into());
        assert!(!super::is_advanced_input(&input));
        input.default_value = Some("C:/Music".into());
        assert!(super::is_advanced_input(&input));
        input.default_value = None;
        input.required = false;
        assert!(super::is_advanced_input(&input));
        input.advanced = false;
        assert!(!super::is_advanced_input(&input));
    }

    #[test]
    fn advanced_values_compare_typed_defaults_empty_and_changed_values() {
        use serde_json::{Value, json};

        let mut input = text_input("value", "值");
        input.advanced = true;
        input.required = false;
        input.kind = InputKind::Number;
        assert_eq!(super::default_json_value(&input), Value::Null);
        assert!(!super::value_differs_from_default(&input, None));
        assert!(!super::value_differs_from_default(
            &input,
            Some(&Value::Null)
        ));
        assert!(!super::value_differs_from_default(
            &input,
            Some(&json!("  "))
        ));
        assert!(super::value_differs_from_default(&input, Some(&json!(0))));

        input.default_value = Some("30".into());
        assert_eq!(super::default_json_value(&input), json!(30));
        assert!(!super::value_differs_from_default(&input, None));
        assert!(!super::value_differs_from_default(&input, Some(&json!(30))));
        assert!(!super::value_differs_from_default(
            &input,
            Some(&json!(30.0))
        ));
        assert!(super::value_differs_from_default(
            &input,
            Some(&Value::Null)
        ));
        assert!(super::value_differs_from_default(&input, Some(&json!(28))));

        input.kind = InputKind::Boolean;
        input.default_value = Some("false".into());
        assert_eq!(super::default_json_value(&input), json!(false));
        assert!(!super::value_differs_from_default(
            &input,
            Some(&json!(false))
        ));
        assert!(super::value_differs_from_default(
            &input,
            Some(&json!(true))
        ));

        input.kind = InputKind::MultiChoice;
        input.choices = vec!["tags".into(), "lyrics".into(), "cover".into()];
        input.default_value = Some("tags|lyrics".into());
        assert_eq!(super::default_json_value(&input), json!(["tags", "lyrics"]));
        assert!(!super::value_differs_from_default(
            &input,
            Some(&json!(["lyrics", "tags"]))
        ));
        assert!(super::value_differs_from_default(&input, Some(&json!([]))));
        assert!(super::value_differs_from_default(
            &input,
            Some(&json!(["tags", "cover"]))
        ));
    }

    #[test]
    fn builtin_advanced_inputs_are_valid_and_templates_bind_their_defaults() {
        use serde_json::json;

        let mut actions = builtin_actions();
        actions.push(super::builtin_action_definition("musicdesk.match_tags").unwrap());
        for action in &actions {
            super::validate_input_schema(&action.inputs).unwrap();
            for input in action.inputs.iter().filter(|input| input.advanced) {
                assert!(
                    super::is_advanced_input(input),
                    "{} / {}",
                    action.id,
                    input.id
                );
                assert!(
                    input.default_value.is_some(),
                    "{} / {}",
                    action.id,
                    input.id
                );
            }
        }

        let download = super::builtin_action_definition("musicdesk.download_tracks").unwrap();
        let connections = download
            .inputs
            .iter()
            .find(|input| input.id == "connections")
            .unwrap();
        assert!(super::is_advanced_input(connections));
        assert!(super::default_json_value(connections).is_null());
        assert!(
            !super::step_from_action(&download)
                .parameters
                .contains_key("connections")
        );

        for (index, expected) in [
            vec![("limit", json!(100)), ("platform", json!("auto"))],
            vec![("overwrite", json!("blank_only"))],
            vec![("overwrite", json!("blank_only"))],
        ]
        .into_iter()
        .enumerate()
        {
            let flow = super::builtin_workflow_template(index).unwrap();
            WorkflowBundle::from_workflow(&flow, &actions).unwrap();
            for (id, value) in expected {
                let input = flow
                    .runtime_inputs
                    .iter()
                    .find(|input| input.id == id)
                    .unwrap();
                assert!(super::is_advanced_input(input), "{id}");
                assert_eq!(super::default_json_value(input), value);
                assert!(
                    flow.steps
                        .iter()
                        .any(|step| step.parameters.get(id) == Some(&json!({"$input": id})))
                );
            }
        }
    }

    #[test]
    fn action_parameter_defaults_and_hints_roundtrip() {
        let mut action = sample().1;
        action.target = ActionTarget::MusicLibrary;
        action.inputs[0].kind = InputKind::Choice;
        action.inputs[0].choices = vec!["A".into(), "B".into()];
        action.inputs[0].placeholder = Some("选择处理方式".into());
        action.inputs[0].default_value = None;
        assert_eq!(
            super::action_input_default(&action.inputs[0]),
            Some(serde_json::Value::String("A".into()))
        );
        assert_eq!(
            super::decode_action_package(&super::encode_action_package(&action).unwrap()).unwrap(),
            action
        );
        let legacy = r#"{"id":"legacy.action","name":"legacy","version":"1","description":"","inputs":[{"id":"mode","label":"mode","kind":"text","required":false,"default_value":null,"choices":[]}],"code":"run"}"#;
        let parsed: CustomAction = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.inputs[0].placeholder, None);
        assert_eq!(parsed.target, ActionTarget::AudioFile);
    }

    #[test]
    fn a_run_log_line_records_flow_and_counts() {
        let path = std::env::temp_dir().join(format!(
            "musicdesk-runs-{}.jsonl",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let flow = Workflow {
            name: "整理".into(),
            ..Default::default()
        };
        let report = ExecutionReport {
            rows: vec![PreviewRow::failure(
                PathBuf::from("c.mp3"),
                "目标已存在".into(),
            )],
            ..ExecutionReport::default()
        };
        let entries = report.log_entries();
        append_run_log(&path, &flow, [1, 0, 1], &entries).unwrap();
        append_run_log(&path, &flow, [1, 0, 1], &entries).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let value: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(value["workflow_name"], "整理");
        assert_eq!(value["files"], 2);
        assert_eq!(value["succeeded"], 1);
        assert_eq!(value["failed"], 1);
        assert_eq!(value["entries"][0]["message"], "目标已存在");
        assert_eq!(value["entries"][0]["path"], "c.mp3");
        std::fs::remove_file(path).ok();
    }
    #[test]
    fn rename_template_uses_embedded_tags_and_rejects_path_escape() {
        let source = PathBuf::from(r"C:\music\old.mp3");
        let step = WorkflowStep {
            action_id: "musicdesk.rename_file".into(),
            parameters: [("pattern".into(), "{title}-{artist}.{ext}".into())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let metadata = crate::library::TrackMetadata {
            title: "Song".into(),
            artist: "Artist".into(),
            ..Default::default()
        };
        assert_eq!(
            rename_target(&source, &step, &metadata, 0, 0).unwrap().0,
            PathBuf::from(r"C:\music\Song-Artist.mp3")
        );
        let unsafe_step = WorkflowStep {
            parameters: [("pattern".into(), "..\\outside.{ext}".into())]
                .into_iter()
                .collect(),
            ..step
        };
        assert!(rename_target(&source, &unsafe_step, &metadata, 0, 0).is_err());
    }

    #[test]
    fn directory_templates_classify_files_and_sanitize_tag_segments() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("source.FLAC");
        fs::write(&source, b"audio data").unwrap();
        let metadata = crate::library::TrackMetadata {
            artist: "Artist/Live".into(),
            album: "Album".into(),
            ..Default::default()
        };
        let step = WorkflowStep {
            action_id: "musicdesk.move_file".into(),
            parameters: [(
                "destination".into(),
                folder
                    .join("{artist}/{album}/{format}-{size_bucket}-{duration_bucket}")
                    .to_string_lossy()
                    .to_string()
                    .into(),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let (target, move_source) = directory_target(
            &source,
            &step,
            true,
            &metadata,
            240,
            fs::metadata(&source).unwrap().len(),
        )
        .unwrap();
        assert!(move_source);
        assert_eq!(
            target,
            folder.join("Artist-Live/Album/flac-小于10MB-3到8分钟/source.FLAC")
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn templates_reject_unknown_fields_and_parent_traversal() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let metadata = crate::library::TrackMetadata::default();
        let step = WorkflowStep {
            action_id: "musicdesk.copy_file".into(),
            parameters: [("destination".into(), "{unknown}".into())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        assert!(directory_target(&source, &step, false, &metadata, 0, 5).is_err());
        let step = WorkflowStep {
            parameters: [(
                "destination".into(),
                folder
                    .join("../outside")
                    .to_string_lossy()
                    .to_string()
                    .into(),
            )]
            .into_iter()
            .collect(),
            ..step
        };
        assert!(directory_target(&source, &step, false, &metadata, 0, 5).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn template_values_are_safe_for_windows_path_segments() {
        assert_eq!(super::sanitize_template_value("CON.txt"), "_CON.txt");
        assert_eq!(super::sanitize_template_value("Lpt2 "), "_Lpt2");
        assert_eq!(super::sanitize_template_value("song."), "song");
        assert_eq!(super::sanitize_template_value("Artist/Live"), "Artist-Live");
    }

    #[test]
    fn classification_values_follow_original_file_across_planned_moves() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let flow = Workflow {
            steps: vec![
                WorkflowStep {
                    action_id: "musicdesk.move_file".into(),
                    parameters: [(
                        "destination".into(),
                        folder.join("{format}").to_string_lossy().to_string().into(),
                    )]
                    .into_iter()
                    .collect(),
                    ..Default::default()
                },
                WorkflowStep {
                    action_id: "musicdesk.move_file".into(),
                    parameters: [(
                        "destination".into(),
                        folder
                            .join("archive/{size_bucket}")
                            .to_string_lossy()
                            .to_string()
                            .into(),
                    )]
                    .into_iter()
                    .collect(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let plan = build_plan(
            std::slice::from_ref(&source),
            &flow,
            &builtin_actions(),
            &serde_json::Map::new(),
        )
        .unwrap();
        assert_eq!(plan[0].target, folder.join("archive/小于10MB/song.mp3"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn batch_preview_marks_every_source_with_duplicate_target() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let first = folder.join("first.flac");
        let second = folder.join("second.mp3");
        fs::write(&first, b"not an audio fixture").unwrap();
        fs::write(&second, b"not an audio fixture").unwrap();
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: "musicdesk.rename_file".into(),
                parameters: [("pattern".into(), "target.mp3".into())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let rows = preview_workflow(
            &[first.clone(), second.clone()],
            &flow,
            &builtin_actions(),
            &serde_json::Map::new(),
        );
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.error.is_some()));
        assert!(
            build_plan(
                &[first, second],
                &flow,
                &builtin_actions(),
                &serde_json::Map::new()
            )
            .is_err()
        );
        fs::remove_dir_all(folder).unwrap();
    }

    fn text_input(id: &str, label: &str) -> ActionInput {
        ActionInput {
            id: id.into(),
            label: label.into(),
            kind: super::InputKind::Text,
            required: true,
            advanced: false,
            default_value: None,
            placeholder: None,
            validation: None,
            choices: Vec::new(),
        }
    }

    fn custom_action(
        id: &str,
        implementation: super::ActionImplementation,
        inputs: Vec<ActionInput>,
    ) -> CustomAction {
        CustomAction {
            id: id.into(),
            name: "自定义动作".into(),
            version: "1.0.0".into(),
            description: String::new(),
            group: String::new(),
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            category: super::ActionCategory::ObjectAction,
            inputs,
            outputs: Vec::new(),
            output_labels: BTreeMap::new(),
            resource_scope: Default::default(),
            concurrency_policy: Default::default(),
            idempotent: false,
            error_policy: Default::default(),
            permissions: Vec::new(),
            required_capabilities: None,
            implementation_hash: String::new(),
            code: String::new(),
            implementation,
        }
    }

    #[test]
    fn a_custom_action_definition_decides_the_executed_target() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let mut action = custom_action(
            "user.add_suffix",
            super::ActionImplementation::Rename {
                pattern: "{title}{param:suffix}.{ext}".into(),
            },
            vec![text_input("suffix", "后缀")],
        );
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                parameters: [("suffix".into(), "-live".into())].into_iter().collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &serde_json::Map::new(),
        );
        assert_eq!(
            rows[0].target.as_deref(),
            Some(folder.join("song-live.mp3").as_path())
        );
        // Editing the action template changes what the executor produces, so
        // the stored definition is the source of truth.
        action.implementation = super::ActionImplementation::Rename {
            pattern: "{title} remix.{ext}".into(),
        };
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &serde_json::Map::new(),
        );
        assert_eq!(
            rows[0].target.as_deref(),
            Some(folder.join("song remix.mp3").as_path())
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn flow_inputs_fill_the_action_template_at_run_time() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let action = custom_action(
            "user.prefix",
            super::ActionImplementation::Rename {
                pattern: "{input:prefix}{title}.{ext}".into(),
            },
            Vec::new(),
        );
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let inputs = [("prefix".to_string(), serde_json::json!("01 "))]
            .into_iter()
            .collect();
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &inputs,
        );
        assert_eq!(
            rows[0].target.as_deref(),
            Some(folder.join("01 song.mp3").as_path())
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn builtin_templates_can_reference_flow_inputs_through_step_parameters() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let action = super::builtin_action_definition("musicdesk.rename_file").unwrap();
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                parameters: [("pattern".into(), "{title}{input:suffix}.{ext}".into())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let inputs = [("suffix".to_string(), serde_json::json!("-live"))]
            .into_iter()
            .collect();
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &inputs,
        );
        assert_eq!(
            rows[0].target.as_deref(),
            Some(folder.join("song-live.mp3").as_path())
        );
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn builtin_rename_with_flow_input_executes_on_disk() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let action = super::builtin_action_definition("musicdesk.rename_file").unwrap();
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                parameters: [("pattern".into(), "{title}{input:suffix}.{ext}".into())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let inputs: serde_json::Map<String, serde_json::Value> =
            [("suffix".to_string(), serde_json::json!("-live"))]
                .into_iter()
                .collect();
        let report = execute_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &inputs,
        )
        .unwrap();
        assert_eq!(report.succeeded, 1, "{:?}", report.rows[0].error);
        assert!(!source.exists());
        assert_eq!(fs::read(folder.join("song-live.mp3")).unwrap(), b"audio");
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn script_instructions_are_validated_before_the_host_touches_the_disk() {
        let current = Path::new("C:/Music/song.mp3");
        let (target, moved) = super::script_instruction_target(
            current,
            &serde_json::json!({"kind":"rename","name":"new.mp3"}),
        )
        .unwrap();
        assert_eq!(target, PathBuf::from("C:/Music/new.mp3"));
        assert!(moved);
        let (target, moved) = super::script_instruction_target(
            current,
            &serde_json::json!({"kind":"copy","destination":"C:/Archive"}),
        )
        .unwrap();
        assert_eq!(target, PathBuf::from("C:/Archive/song.mp3"));
        assert!(!moved);
        let (target, moved) =
            super::script_instruction_target(current, &serde_json::json!({"kind":"skip"})).unwrap();
        assert_eq!(target, current);
        assert!(!moved);
        assert!(
            super::script_instruction_target(
                current,
                &serde_json::json!({"kind":"rename","name":"../escape.mp3"}),
            )
            .is_err()
        );
        assert!(
            super::script_instruction_target(
                current,
                &serde_json::json!({"kind":"move","destination":"relative/dir"}),
            )
            .is_err()
        );
        assert!(
            super::script_instruction_target(
                current,
                &serde_json::json!({"kind":"move","destination":"C:/a/../b"}),
            )
            .is_err()
        );
        assert!(
            super::script_instruction_target(current, &serde_json::json!({"kind":"run"})).is_err()
        );
    }
    #[test]
    fn multi_choice_parameters_validate_as_a_subset_of_the_declared_options() {
        let input = ActionInput {
            id: "tags".into(),
            label: "标签".into(),
            kind: InputKind::MultiChoice,
            required: false,
            advanced: false,
            default_value: None,
            placeholder: None,
            validation: None,
            choices: vec!["a".into(), "b".into(), "c".into()],
        };
        super::validate_action_input(
            std::slice::from_ref(&input),
            &serde_json::json!({"tags": ["a", "c"]}),
        )
        .unwrap();
        assert!(
            super::validate_action_input(
                std::slice::from_ref(&input),
                &serde_json::json!({"tags": ["a", "z"]}),
            )
            .is_err()
        );
    }
    #[test]
    fn actions_without_an_executor_are_blocked_with_a_readable_reason() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let action = custom_action(
            "user.script_only",
            super::ActionImplementation::Unsupported,
            Vec::new(),
        );
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &serde_json::Map::new(),
        );
        let error = rows[0].error.as_deref().unwrap_or_default();
        assert!(error.contains("未接入执行器"), "{error}");
        assert!(
            build_plan(
                std::slice::from_ref(&source),
                &flow,
                std::slice::from_ref(&action),
                &serde_json::Map::new(),
            )
            .is_err()
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn required_parameters_are_checked_against_the_action_definition() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"audio").unwrap();
        let action = custom_action(
            "user.needs_suffix",
            super::ActionImplementation::Rename {
                pattern: "{title}{param:suffix}.{ext}".into(),
            },
            vec![text_input("suffix", "后缀")],
        );
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let rows = preview_workflow(
            std::slice::from_ref(&source),
            &flow,
            std::slice::from_ref(&action),
            &serde_json::Map::new(),
        );
        let error = rows[0].error.as_deref().unwrap_or_default();
        assert!(error.contains("缺少必填参数"), "{error}");
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn preflight_refuses_to_replace_existing_target() {
        let folder = std::env::temp_dir().join(format!("musicdesk-workbench-{}", new_id()));
        let destination = folder.join("out");
        fs::create_dir_all(&destination).unwrap();
        let source = folder.join("song.mp3");
        fs::write(&source, b"source").unwrap();
        fs::write(destination.join("song.mp3"), b"keep existing").unwrap();
        let flow = Workflow {
            steps: vec![WorkflowStep {
                action_id: "musicdesk.copy_file".into(),
                parameters: [(
                    "destination".into(),
                    destination.to_string_lossy().to_string().into(),
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(
            execute_workflow(
                std::slice::from_ref(&source),
                &flow,
                &builtin_actions(),
                &serde_json::Map::new(),
            )
            .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(
            fs::read(destination.join("song.mp3")).unwrap(),
            b"keep existing"
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn script_host_apis_support_path_fs_tags_and_lyrics_in_sandbox() {
        assert!(super::is_supported_capability("fs_scan"));
        assert!(super::is_supported_capability("fs_write"));
        assert!(super::is_supported_capability("tags_read"));
        assert!(super::is_supported_capability("lyrics"));
        assert!(super::is_supported_capability("http"));
        assert!(super::is_supported_capability("path"));
        assert!(!super::is_supported_capability("unknown_host_cap"));

        let dir = std::env::temp_dir().join(format!("musicdesk-js-host-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let src_txt = dir.join("note.txt");
        let out_txt = dir.join("out.txt");
        fs::write(&src_txt, "hello-world").unwrap();

        let script = r#"
        async function run(ctx, item, input) {
            ctx.reportProgress("testing");
            const safe = ctx.path.sanitizeSegment("Singer:A/B");
            const tpl = ctx.path.renderTemplate("{artist} - {title}.{ext}", { artist: "A", title: "B", ext: "flac" });
            const exists = ctx.fs.exists(input.src);
            const stat = ctx.fs.stat(input.src);
            const read = ctx.fs.readText(input.src);
            const w1 = ctx.fs.writeText(input.out, "first", false);
            const sim = ctx.lyrics.convertChinese("音樂下載", false);
            const parsed = ctx.lyrics.parse("[00:01.00]Line1\n[00:02.00]Line2");
            const lrc = ctx.lyrics.convert("[00:01.00]Line1", "lrc");
            ctx.log("info", safe);
            return { safe, tpl, exists, isFile: stat.isFile, read, w1, sim, lines: parsed.lineCount, lrc };
        }
        "#;
        let item = serde_json::json!({
            "path": src_txt.to_string_lossy(),
            "file_name": "note.txt",
            "stem": "note",
            "extension": "txt"
        });
        let input = serde_json::json!({
            "src": src_txt.to_string_lossy(),
            "out": out_txt.to_string_lossy(),
        });

        let (dry_vals, logs) =
            super::evaluate_js_runner(script, std::slice::from_ref(&item), &input, true).unwrap();
        assert_eq!(dry_vals[0]["tpl"], serde_json::json!("A - B.flac"));
        assert_eq!(dry_vals[0]["safe"], serde_json::json!("Singer_A_B"));
        assert_eq!(dry_vals[0]["exists"], serde_json::json!(true));
        assert_eq!(dry_vals[0]["isFile"], serde_json::json!(true));
        assert_eq!(dry_vals[0]["read"], serde_json::json!("hello-world"));
        assert_eq!(dry_vals[0]["w1"]["dryRun"], serde_json::json!(true));
        assert_eq!(dry_vals[0]["sim"], serde_json::json!("音乐下载"));
        assert_eq!(dry_vals[0]["lines"], serde_json::json!(2));
        assert!(!out_txt.exists(), "dryRun must not write out_txt");
        assert!(logs.iter().any(|l| l.contains("testing")));

        let (real_vals, _) =
            super::evaluate_js_runner(script, std::slice::from_ref(&item), &input, false).unwrap();
        assert_eq!(real_vals[0]["w1"]["skipped"], serde_json::json!(false));
        assert_eq!(fs::read_to_string(&out_txt).unwrap(), "first");

        let (skip_vals, _) =
            super::evaluate_js_runner(script, std::slice::from_ref(&item), &input, false).unwrap();
        assert_eq!(
            skip_vals[0]["w1"]["skipped"],
            serde_json::json!(true),
            "writeText with overwrite=false must not overwrite existing files"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quickjs_errors_report_details_and_builtin_rename_sample_runs() {
        let item = serde_json::json!({
            "path": "C:\\Music\\song.flac",
            "file_name": "song.flac",
            "stem": "song",
            "extension": "flac",
            "artist": "Singer",
            "title": "Track"
        });
        let err = super::evaluate_js_runner(
            "async function run(ctx, item, input) { throw new TypeError('missing template arg'); }",
            std::slice::from_ref(&item),
            &serde_json::json!({}),
            true,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("missing template arg"),
            "expected JS error message, got: {err}"
        );
        assert!(
            !err.contains("Exception generated by QuickJS"),
            "must not leak opaque QuickJS error: {err}"
        );

        let builtin = builtin_actions()
            .into_iter()
            .find(|a| a.id == "musicdesk.rename_file")
            .expect("rename_file builtin");
        let code = super::action_source::effective_script_body(&builtin);
        assert!(
            !code.trim().is_empty(),
            "builtin rename_file must have effective JS script body"
        );
        let (vals, _logs) = super::evaluate_js_runner(
            &code,
            std::slice::from_ref(&item),
            &serde_json::json!({ "template": "{stem}_renamed.{ext}" }),
            true,
        )
        .expect("builtin rename_file sample should execute cleanly");
        assert!(
            vals[0].is_object(),
            "expected structured plan object, got {}",
            vals[0]
        );
    }
}
