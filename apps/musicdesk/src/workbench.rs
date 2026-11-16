//! Versioned automation workspace data model and portable workflow bundles.
use crate::{theme_color, theme_rgba, ui, workspace::label};
use anyhow::{Context as AnyhowContext, Result, bail};
use gpui::{prelude::*, *};
use gpui_component::{
    StyledExt,
    button::Button,
    input::{InputState, TextInput},
    popup_menu::PopupMenuExt,
    scroll::{ScrollHandleOffsetable, ScrollbarAxis},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const WORKFLOW_FORMAT_VERSION: u32 = 1;
pub const ACTION_PACKAGE_FORMAT_VERSION: u32 = 1;
const ACTION_SOURCE_LIMIT: usize = 1024 * 1024;
const ACTION_OUTPUT_LIMIT: usize = 256 * 1024;
const WORKBENCH_GROUP_ROW_HEIGHT: f32 = 40.;

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchAddAction {
    pub index: usize,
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
pub(crate) struct WorkbenchSetRunChoice {
    pub input_id: String,
    pub value: String,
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
    let top_row = (scroll_y.max(0.) / WORKBENCH_GROUP_ROW_HEIGHT).floor() as usize;
    let current_index = if matches!(rows.get(top_row), Some(WorkbenchDisplayRow::Group(..))) {
        top_row
    } else {
        rows[..top_row.min(rows.len())]
            .iter()
            .rposition(|row| matches!(row, WorkbenchDisplayRow::Group(..)))?
    };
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
    pub kind: InputKind,
    pub required: bool,
}

impl ActionTarget {
    fn label(self) -> &'static str {
        match self {
            Self::AudioFile => "音频文件",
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
}

impl crate::MusicDesk {
    fn workbench_action_library_items(&self) -> Vec<CustomAction> {
        let mut actions = builtin_action_ids()
            .into_iter()
            .filter_map(|id| {
                let default = builtin_action_definition(id)?;
                Some(
                    self.workbench_state
                        .custom_actions
                        .iter()
                        .find(|action| action.id == id)
                        .cloned()
                        .unwrap_or(default),
                )
            })
            .collect::<Vec<_>>();
        actions.extend(
            self.workbench_state
                .custom_actions
                .iter()
                .filter(|action| !is_builtin_action_id(&action.id))
                .cloned(),
        );
        actions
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
        Button::new("workbench-sort-menu")
            .icon(gpui_component::Icon::default().path("icons/arrow-down-a-z.svg"))
            .tooltip("排序方式")
            .popup_menu(move |mut menu, _, _| {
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
            })
    }

    pub(crate) fn render_workbench(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.workbench_state;
        let selected = self.workbench_selected.as_deref();
        let selected_flow = state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == selected)
            .cloned();
        let custom_action_menu = state
            .custom_actions
            .iter()
            .filter(|action| !is_builtin_action_id(&action.id))
            .map(|action| action.name.clone())
            .collect::<Vec<_>>();
        let mut groups =
            std::collections::BTreeMap::<String, (String, Vec<(PathBuf, String)>)>::new();
        let asset_keys = state
            .assets
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .map(|value| value.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let extension = path
                    .extension()
                    .map(|value| value.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let (size, modified) = self
                    .workbench_asset_metadata
                    .get(path)
                    .copied()
                    .unwrap_or_default();
                (path.clone(), (name, extension, size, modified))
            })
            .collect::<HashMap<_, _>>();
        let mut assets = state.assets.clone();
        assets.sort_by(|left, right| {
            let left_key = &asset_keys[left];
            let right_key = &asset_keys[right];
            let primary = match self.workbench_asset_sort {
                WorkbenchAssetSort::Name => left_key.0.cmp(&right_key.0),
                WorkbenchAssetSort::Type => left_key.1.cmp(&right_key.1),
                WorkbenchAssetSort::Size => left_key.2.cmp(&right_key.2),
                WorkbenchAssetSort::Modified => left_key.3.cmp(&right_key.3),
                WorkbenchAssetSort::Path => std::cmp::Ordering::Equal,
            };
            let ordering = primary.then_with(|| {
                left.to_string_lossy()
                    .to_lowercase()
                    .cmp(&right.to_string_lossy().to_lowercase())
            });
            if self.workbench_asset_sort_descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
        for path in assets {
            let root = state
                .folders
                .iter()
                .filter(|folder| path.starts_with(&folder.path))
                .max_by_key(|folder| folder.path.components().count())
                .map(|folder| folder.path.clone());
            let (key, title, display) = if let Some(root) = root {
                let key = root.to_string_lossy().into_owned();
                let title = root
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| key.clone());
                let display = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                (key, title, display)
            } else {
                (
                    "__manual__".to_string(),
                    "手动导入".to_string(),
                    path.display().to_string(),
                )
            };
            groups
                .entry(key)
                .or_insert_with(|| (title, Vec::new()))
                .1
                .push((path, display));
        }
        let mut display_rows = Vec::new();
        for (key, (title, files)) in groups {
            display_rows.push(WorkbenchDisplayRow::Group(key.clone(), title, files.len()));
            if !self.workbench_collapsed_groups.contains(&key) {
                display_rows.extend(
                    files
                        .into_iter()
                        .map(|(path, label)| WorkbenchDisplayRow::Asset(path, label)),
                );
            }
        }
        let visible_paths: Arc<Vec<PathBuf>> = Arc::new(
            display_rows
                .iter()
                .filter_map(|row| match row {
                    WorkbenchDisplayRow::Asset(path, _) => Some(path.clone()),
                    _ => None,
                })
                .collect(),
        );
        let count = display_rows.len();
        let scroll_y = -f32::from(ScrollHandleOffsetable::offset(&self.scrollers.workbench).y);
        let sticky_overlay: Option<AnyElement> = sticky_workbench_group(&display_rows, scroll_y)
            .map(|(key, title, group_count, offset_y)| {
                let collapsed = self.workbench_collapsed_groups.contains(&key);
                let toggle_key = key.clone();
                div()
                    .id("workbench-sticky-group")
                    .children(ui::layout_probe("workbench-sticky-group"))
                    .absolute()
                    .top(px(offset_y))
                    .left_0()
                    .right_0()
                    .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(crate::workspace::line())
                    .bg(ui::tokens::subtle())
                    .child(ui::icon(
                        if collapsed {
                            "chevron-right"
                        } else {
                            "arrow-down"
                        },
                        14.,
                        ui::tokens::text_tertiary(),
                    ))
                    .child(ui::icon("folder", 15., theme_color(0x6886a8, 0xa5bfdc)))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(label(format!("{} 项", group_count)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.workbench_collapsed_groups.remove(&toggle_key) {
                                this.workbench_collapsed_groups.insert(toggle_key.clone());
                            }
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            });
        let view = cx.entity().downgrade();
        let rows = uniform_list("workbench-assets", count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .map(|index| match &display_rows[index] {
                        WorkbenchDisplayRow::Group(key, title, group_count) => {
                            let key = key.clone();
                            let collapsed = this.workbench_collapsed_groups.contains(&key);
                            div()
                                .id(("workbench-group", index))
                                .children(ui::layout_probe("workbench-folder-row"))
                                .w_full()
                                .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                                .px(px(14.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .border_b_1()
                                .border_color(crate::workspace::line())
                                .child(ui::icon(
                                    if collapsed {
                                        "chevron-right"
                                    } else {
                                        "arrow-down"
                                    },
                                    14.,
                                    crate::workspace::muted(),
                                ))
                                .child(ui::icon("folder", 15., theme_color(0x6886a8, 0xa5bfdc)))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title.clone()),
                                )
                                .child(label(format!("{} 项", group_count)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.workbench_collapsed_groups.remove(&key) {
                                        this.workbench_collapsed_groups.insert(key.clone());
                                    }
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        WorkbenchDisplayRow::Asset(path, display) => {
                            let path = path.clone();
                            let remove_path = path.clone();
                            let visible = visible_paths.clone();
                            let shown = display.clone();
                            let selected = this.workbench_selected_assets.contains(&path);
                            let file_name = path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| shown.clone());
                            div()
                                .id(("workbench-asset", index))
                                .children(ui::layout_probe("workbench-grouped-asset"))
                                .w_full()
                                .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                                .pl(px(42.))
                                .pr(px(14.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .when(selected, |d| d.bg(ui::tokens::accent_soft()))
                                .hover(|style| style.bg(ui::tokens::subtle()))
                                .child(ui::icon(
                                    if is_workspace_file(&path)
                                        && !crate::domain::supported_audio_path(&path)
                                    {
                                        "audio-lines"
                                    } else {
                                        "file-audio"
                                    },
                                    15.,
                                    ui::tokens::text_tertiary(),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .children(ui::layout_probe(
                                            "workbench-grouped-asset-content",
                                        ))
                                        .child(
                                            div()
                                                .text_ellipsis()
                                                .text_size(px(13.))
                                                .line_height(px(18.))
                                                .child(file_name.clone()),
                                        )
                                        .when(shown != file_name, |d| {
                                            d.child(
                                                div()
                                                    .text_ellipsis()
                                                    .text_size(px(11.))
                                                    .line_height(px(15.))
                                                    .text_color(ui::tokens::text_tertiary())
                                                    .child(shown),
                                            )
                                        }),
                                )
                                .child(label(
                                    path.extension()
                                        .map(|value| value.to_string_lossy().to_uppercase())
                                        .unwrap_or_else(|| "文件".into()),
                                ))
                                .child(label(
                                    asset_keys
                                        .get(&path)
                                        .map(|key| format_workbench_size(key.2))
                                        .unwrap_or_else(|| "大小未知".into()),
                                ))
                                .child(
                                    ui::icon_button(
                                        ("workbench-remove-asset", index),
                                        "x",
                                        "从工作台移除",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.workbench_remove_asset_path(&remove_path, cx)
                                        },
                                    )),
                                )
                                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                    crate::selection::select(
                                        &mut this.workbench_selected_assets,
                                        &mut this.workbench_selection_anchor,
                                        &visible,
                                        &path,
                                        event.modifiers().shift,
                                        event.modifiers().control || event.modifiers().platform,
                                        false,
                                    );
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(self.scrollers.workbench.clone());
        let flows = state.workflows.clone();
        let selected_flow_id = self.workbench_selected.clone();
        let workbench_busy = self.workbench_busy;
        let flow_entity = cx.entity().downgrade();
        let flow_rows = uniform_list("workbench-flow-items", flows.len(), move |range, _, cx| {
            flow_entity
                .update(cx, |_this, cx| {
                    range
                        .filter_map(|index| flows.get(index).map(|flow| (index, flow)))
                        .map(|(index, flow)| {
                            let id = flow.id.clone();
                            let delete_id = id.clone();
                            let run_id = id.clone();
                            let drag_id = id.clone();
                            let name = flow.name.clone();
                            let selected = selected_flow_id.as_deref() == Some(id.as_str());
                            div()
                                .id(SharedString::from(format!("workbench-flow-{}", id)))
                                .children(ui::layout_probe("workbench-flow-item"))
                                .w_full()
                                .h(px(40.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded(px(7.))
                                .cursor(CursorStyle::OpenHand)
                                .when(selected, |d| d.bg(theme_rgba(0x3984f018, 0x80aef926)))
                                .child(ui::icon("grip", 14., crate::workspace::muted()))
                                .child(div().flex_1().min_w_0().text_ellipsis().child(name.clone()))
                                .child(
                                    div()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                        )
                                        .child(
                                            div()
                                                .children(ui::layout_probe("workbench-run-flow"))
                                                .child(
                                                    ui::icon_button(
                                                        ("workbench-run-flow", index),
                                                        "play",
                                                        "执行此流程",
                                                    )
                                                    .when(workbench_busy, |d| d.opacity(0.35))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.workbench_prepare_run(
                                                                &run_id, window, cx,
                                                            )
                                                        },
                                                    )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                        )
                                        .child(
                                            ui::icon_button(
                                                ("workbench-delete-flow", index),
                                                "trash-2",
                                                "删除流程",
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.workbench_state
                                                        .workflows
                                                        .retain(|flow| flow.id != delete_id);
                                                    if this.workbench_selected.as_deref()
                                                        == Some(delete_id.as_str())
                                                    {
                                                        this.workbench_selected = None;
                                                        this.workbench_selected_step = None;
                                                    }
                                                    this.workbench_persist(cx);
                                                    cx.notify();
                                                }),
                                            ),
                                        ),
                                )
                                .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                                    d.border_1().border_color(ui::tokens::accent())
                                })
                                .on_drag(
                                    WorkbenchReorderDrag {
                                        kind: WorkbenchReorderKind::Workflow,
                                        id: drag_id.clone(),
                                    },
                                    |drag, _, _, cx| {
                                        cx.new(|_| {
                                            WorkbenchDragPreview(format!("移动流程 · {}", drag.id))
                                        })
                                    },
                                )
                                .on_drop(cx.listener({
                                    let target = id.clone();
                                    move |this, drag: &WorkbenchReorderDrag, _, cx| {
                                        if drag.kind == WorkbenchReorderKind::Workflow {
                                            this.workbench_reorder_flow(&drag.id, &target, cx);
                                        }
                                    }
                                }))
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        this.workbench_selected = Some(id.clone());
                                        if event.click_count() < 2 {
                                            cx.notify();
                                            return;
                                        }
                                        this.workbench_selected_step = None;
                                        this.open_overlay(
                                            crate::overlays::Overlay::WorkflowEditor,
                                            cx,
                                        );
                                        let parallelism = this
                                            .workbench_state
                                            .workflows
                                            .iter()
                                            .find(|flow| flow.id == id)
                                            .map(|flow| flow.parallelism)
                                            .unwrap_or(2)
                                            .to_string();
                                        this.workbench_parallelism_input.update(cx, |input, cx| {
                                            input.set_value(parallelism, window, cx)
                                        });
                                        if let Some(flow) = this
                                            .workbench_state
                                            .workflows
                                            .iter()
                                            .find(|flow| flow.id == id)
                                            .cloned()
                                        {
                                            this.workbench_load_flow_inputs(&flow, window, cx);
                                        }
                                        this.workbench_name_input.update(cx, |input, cx| {
                                            input.set_value(name.clone(), window, cx)
                                        });
                                        this.workbench_parameter_input.update(cx, |input, cx| {
                                            input.set_value(String::new(), window, cx)
                                        });
                                        cx.notify();
                                    },
                                ))
                                .into_any_element()
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .size_full()
        .track_scroll(self.scrollers.workbench_flows.clone());
        div()
            .id("workbench-root")
            .w_full()
            .relative()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.workbench_import_external(paths.paths().to_vec(), cx)))
            .children(ui::layout_probe("workbench-root"))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "批量整理，一步到位",
                Some("导入文件组成工作集，再用流程批量重命名、复制或移动".into()),
                Vec::new(),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(ui::metrics::GUTTER))
                    .pb(px(ui::metrics::GUTTER))
                    .flex()
                    .when(self.compact_layout, |d| d.flex_col())
                    .when(!self.compact_layout, |d| d.flex_row())
                    .gap(px(18.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(self.compact_layout, |d| d.w_full().min_h_0())
                            .relative()
                            .children(ui::layout_probe("workbench-files-panel"))
                            .flex()
                            .flex_col()
                            .relative()
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .bg(ui::tokens::raised())
                            .child(
                                div()
                                    .children(ui::layout_probe("workbench-files-header"))
                                    .px(px(12.))
                                    .py(px(8.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .line_height(px(20.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("工作文件"),
                                            )
                                            .child(label(format!(
                                                "{} 个文件 · {} 个目录",
                                                state.assets.len(),
                                                state.folders.len()
                                            ))),
                                    )
                                    .child(ui::icon_button("workbench-import-files", "file-input", "导入文件").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_pick_files(window, cx)),
                                    ))
                                    .child(ui::icon_button("workbench-import-folder", "folder-open", "导入文件夹").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_pick_folder(window, cx)),
                                    ))
                                    .child(self.workbench_sort_menu())
                                    .when(!self.workbench_selected_assets.is_empty(), |d| {
                                        d.child(ui::icon_button("workbench-remove-selection", "trash-2", "移除所选文件").on_click(cx.listener(|this, _, _, cx| {
                                            let selected = this.workbench_selected_assets.clone();
                                            this.workbench_state.assets.retain(|path| !selected.contains(path));
                                            this.workbench_selected_assets.clear();
                                            this.workbench_selection_anchor = None;
                                            this.workbench_persist(cx);
                                            cx.notify();
                                        })))
                                    }),
                            )
                            .child(
                                div()
                                    .h(px(if self.compact_layout { 120. } else { 300. }))
                                    .flex_none()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(ui::list_viewport(
                                        &self.scrollers.workbench_motion,
                                        &self.scrollers.workbench_bar,
                                        &self.scrollers.workbench,
                                        Some("workbench-assets-viewport"),
                                        sticky_overlay,
                                        rows.into_any_element(),
                                    )),
                            )
                    )
                    .child(
                        div()
                            .when(self.compact_layout, |d| d.w_full().h(px(240.)))
                            .when(!self.compact_layout, |d| d.w(px(280.)))
                            .flex_none()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .children(ui::layout_probe("workbench-flow-panel"))
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .bg(ui::tokens::raised())
                            .child(
                                div()
                                    .children(ui::layout_probe("workbench-flow-header"))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .line_height(px(20.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("自动化流程"),
                                            )
                                            .child(label(format!("{} 个", state.workflows.len()))),
                                    )
                                    .child(ui::icon_button("workbench-new-flow", "plus", "新建流程").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_add_flow(window, cx)),
                                    ))
                                    .child(ui::icon_button("workbench-import-flow", "file-input", "导入流程").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_import_flow(window, cx)),
                                    ))
                                    .child(ui::icon_button("workbench-export-flow", "file-output", "导出所选流程").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_export_flow(window, cx)),
                                    ).when(selected_flow.is_none(), |d| d.opacity(0.35)))
                                    .child(ui::icon_button("workbench-manage-actions", "blocks", "动作库").on_click(
                                        cx.listener(|this, _, window, cx| this.workbench_open_action_library(window, cx)),
                                    ))
                                    .child(ui::icon_button("workbench-preview", "scan-search", "预览变更").on_click(
                                        cx.listener(|this, _, _, cx| this.workbench_make_preview(cx)),
                                    )),
                            )
                            .child(
                                div()
                                    .h(px(if self.compact_layout { 120. } else { 300. }))
                                    .flex_none()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(ui::list_viewport(
                                        &self.scrollers.workbench_flows_motion,
                                        &self.scrollers.workbench_flows_bar,
                                        &self.scrollers.workbench_flows,
                                        Some("workbench-flow-list"),
                                        None,
                                        flow_rows.into_any_element(),
                                    )),
                            )
                            .when_some(
                                selected_flow
                                    .clone()
                                    .filter(|_| self.overlay_open(crate::overlays::Overlay::WorkflowEditor)),
                                |d, flow| {
                                let flow_id = flow.id.clone();
                                let steps = flow.steps.clone();
                                let selected_step = self.workbench_selected_step.as_deref();
                                let directory_action = steps.iter().find(|step| Some(step.id.as_str()) == selected_step)
                                    .is_some_and(|step| matches!(step.action_id.as_str(), "musicdesk.move_file" | "musicdesk.copy_file"));
                                let parameter_help = steps.iter().find(|step| Some(step.id.as_str()) == selected_step)
                                    .map(|step| step_parameter_help(step, &state.custom_actions))
                                    .unwrap_or_else(|| "先添加并选择一个步骤".into());
                                d.child(
                                    div()
                                        .px(px(12.))
                                        .pt(px(8.))
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .max_h(px(280.))
                                        .min_h_0()
                                        .scrollable(ScrollbarAxis::Vertical)
                                        .child(
                                            div()
                                                .flex()
                                                .gap_2()
                                                .child(
                                                    TextInput::new(&self.workbench_name_input)
                                                        .w_full(),
                                                )
                                                .child(
                                                    ui::icon_button(
                                                        "workbench-save-flow",
                                                        "save",
                                                        "保存流程",
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let name = this
                                                            .workbench_name_input
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_string();
                                                        let parallelism = this
                                                            .workbench_parallelism_input
                                                            .read(cx)
                                                            .value()
                                                            .parse::<usize>()
                                                            .ok();
                                                        if name.is_empty() {
                                                            this.show_toast(
                                                                "流程名称不能为空",
                                                                true,
                                                                cx,
                                                            );
                                                            return;
                                                        }
                                                        if !parallelism.is_some_and(|value| {
                                                            (1..=32).contains(&value)
                                                        }) {
                                                            this.show_toast(
                                                                "并行度应为 1 到 32",
                                                                true,
                                                                cx,
                                                            );
                                                            return;
                                                        }
                                                        if let Some(flow) = this
                                                            .workbench_state
                                                            .workflows
                                                            .iter_mut()
                                                            .find(|flow| {
                                                                Some(flow.id.as_str())
                                                                    == this
                                                                        .workbench_selected
                                                                        .as_deref()
                                                            })
                                                        {
                                                            flow.name = name;
                                                            flow.parallelism = parallelism.unwrap();
                                                        }
                                                        this.workbench_persist(cx);
                                                        cx.notify();
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(label("并行度"))
                                                .child(
                                                    TextInput::new(
                                                        &self.workbench_parallelism_input,
                                                    )
                                                    .w(px(72.)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(theme_color(0x777b80, 0xa4a7ab))
                                                        .child("1–32 首文件并行"),
                                                ),
                                        )
                                        .child(label("步骤"))
                                        .children(steps.clone().into_iter().enumerate().map(
                                            |(index, step)| {
                                                let id = step.id.clone();
                                                let remove_id = id.clone();
                                                let active =
                                                    selected_step == Some(step.id.as_str());
                                                div()
                                                    .id(("workbench-step", index))
                                                    .w_full()
                                                    .px(px(7.))
                                                    .py(px(4.))
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .rounded(px(7.))
                                                    .when(active, |d| {
                                                        d.bg(theme_rgba(0x3984f018, 0x80aef926))
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .text_ellipsis()
                                                            .child(action_label(&step.action_id, &state.custom_actions)),
                                                    )
                                                    .child(
                                                        ui::icon_button(
                                                            ("workbench-step-up", index),
                                                            "arrow-up",
                                                            "上移",
                                                        )
                                                        .on_click(cx.listener({
                                                            let flow_id = flow_id.clone();
                                                            let id = id.clone();
                                                            move |this, _, _, cx| {
                                                                this.workbench_move_step(
                                                                    &flow_id, &id, false, cx,
                                                                )
                                                            }
                                                        })),
                                                    )
                                                    .child(
                                                        ui::icon_button(
                                                            ("workbench-step-down", index),
                                                            "arrow-down",
                                                            "下移",
                                                        )
                                                        .on_click(cx.listener({
                                                            let flow_id = flow_id.clone();
                                                            let id = id.clone();
                                                            move |this, _, _, cx| {
                                                                this.workbench_move_step(
                                                                    &flow_id, &id, true, cx,
                                                                )
                                                            }
                                                        })),
                                                    )
                                                    .child(
                                                        ui::icon_button(
                                                            ("workbench-step-remove", index),
                                                            "x",
                                                            "移除步骤",
                                                        )
                                                        .on_click(cx.listener({
                                                            let flow_id = flow_id.clone();
                                                            move |this, _, _, cx| {
                                                                this.workbench_remove_step(
                                                                    &flow_id, &remove_id, cx,
                                                                )
                                                            }
                                                        })),
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.workbench_select_step(&id, window, cx);
                                                        },
                                                    ))
                                                    .into_any_element()
                                            },
                                        ))
                                        .children(workbench_add_action_controls(
                                            "workbench-add-action",
                                            selected_step.and_then(|id| steps.iter().position(|step| step.id == id)),
                                            &custom_action_menu,
                                            self.compact_layout,
                                        ))
                                        .child(div().flex().gap_2()
                                            .child(TextInput::new(&self.workbench_parameter_input).w_full().h(px(100.)))
                                            .when(directory_action, |d| d.child(ui::icon_button("workbench-pick-destination", "folder-open", "选择目标文件夹")
                                                .on_click(cx.listener(|this, _, window, cx| this.workbench_pick_destination(window, cx))))))
                                        .child(div().text_size(px(11.)).text_color(theme_color(0x777b80, 0xa4a7ab)).child(parameter_help))
                                        .child(
                                            ui::button("workbench-save-parameter", "保存步骤参数")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.workbench_save_parameter(cx)
                                                })),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .px(px(12.))
                                    .py(px(8.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("预览 · {} 项", self.workbench_preview.len())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .children(self.workbench_preview.iter().map(|row| {
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .px(px(12.))
                                            .py(px(5.))
                                            .text_size(px(11.))
                                            .whitespace_normal()
                                            .text_color(if row.error.is_some() {
                                                theme_color(0xc33c46, 0xff858b)
                                            } else {
                                                theme_color(0x696d72, 0xa4a7ab)
                                            })
                                            .child(format!(
                                                "{}  →  {}",
                                                row.source.display(),
                                                row.target
                                                    .as_deref()
                                                    .map(|p| p.display().to_string())
                                                    .unwrap_or_else(|| row
                                                        .error
                                                        .clone()
                                                        .unwrap_or_else(|| "未变更".into()))
                                            ))
                                            .into_any_element()
                                    })),
                            ),
                    ),
            )
            .when(self.overlay_open(crate::overlays::Overlay::WorkflowEditor), |d| {
                d.child(self.render_workflow_editor(cx))
            })
            .when(self.overlay_open(crate::overlays::Overlay::ActionLibrary), |d| {
                d.child(self.render_action_library(cx))
            })
            .when(self.workbench_pending_action_import.is_some(), |d| {
                d.child(self.render_action_import_review(cx))
            })
            .when(self.workbench_pending_flow_import.is_some(), |d| {
                d.child(self.render_flow_import_review(cx))
            })
            .when(self.workbench_run_dialog.is_some(), |d| {
                d.child(self.render_run_dialog(cx))
            })
            .when(self.workbench_pending_run.is_some(), |d| {
                d.child(deferred(
                    div().id("workbench-conflict-dialog").absolute().inset_0().occlude().flex().items_center().justify_center().bg(rgba(0x00000070))
                        .child(div().w(px(420.)).px(px(22.)).py(px(20.)).rounded(px(12.)).border_1().border_color(crate::workspace::line()).bg(theme_color(0xf7f8fa, 0x242528)).shadow_md().flex().flex_col().gap_3()
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("流程存在并发冲突"))
                            .child(label("另一个流程正在对相同文件执行相同动作。继续并行可能争用源文件或产生重复结果。"))
                            .child(div().flex().justify_end().gap_2()
                                .child(ui::button("workbench-conflict-cancel", "取消").on_click(cx.listener(|this,_,_,cx| { this.workbench_pending_run = None; cx.notify(); })))
                                .child(ui::primary_button("workbench-conflict-continue", "play", "仍然并行运行").on_click(cx.listener(|this,_,_,cx| this.workbench_confirm_parallel_run(cx))))))
                ).into_any_element())
            })
    }

    fn render_run_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.workbench_run_dialog.as_ref() else {
            return div().into_any_element();
        };
        let flow_name = dialog.flow.name.clone();
        let file_count = dialog.files.len();
        let preview = dialog.preview.clone();
        let has_errors = preview
            .as_ref()
            .is_some_and(|rows| rows.iter().any(|row| row.error.is_some()));
        let preview_ready = preview.is_some();
        let mut fields = Vec::new();
        for (index, input) in dialog.flow.runtime_inputs.iter().enumerate() {
            let Some(field) = dialog.fields.get(&input.id) else {
                continue;
            };
            let title = format!("{}{}", input.label, if input.required { " *" } else { "" });
            let control: AnyElement =
                match input.kind {
                    InputKind::Boolean => {
                        let field = field.clone();
                        let checked = field.read(cx).value() == "true";
                        gpui_component::checkbox::Checkbox::new(("run-input-bool", index))
                            .checked(checked)
                            .label(if checked { "是" } else { "否" })
                            .on_click(cx.listener(move |_, _, window, cx| {
                                let next = if field.read(cx).value() == "true" {
                                    "false"
                                } else {
                                    "true"
                                };
                                field.update(cx, |state, cx| state.set_value(next, window, cx));
                            }))
                            .into_any_element()
                    }
                    InputKind::Choice => {
                        let current = field.read(cx).value().to_string();
                        let input_id = input.id.clone();
                        Button::new(("run-input-choice", index))
                            .label(if current.is_empty() {
                                "选择...".to_string()
                            } else {
                                current.clone()
                            })
                            .popup_menu({
                                let choices = input.choices.clone();
                                move |mut menu, _, _| {
                                    for choice in &choices {
                                        menu = menu.menu_with_check(
                                            choice.clone(),
                                            choice == &current,
                                            Box::new(WorkbenchSetRunChoice {
                                                input_id: input_id.clone(),
                                                value: choice.clone(),
                                            }),
                                        );
                                    }
                                    menu
                                }
                            })
                            .into_any_element()
                    }
                    InputKind::File | InputKind::Folder => {
                        let directory = input.kind == InputKind::Folder;
                        let picker = field.clone();
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(TextInput::new(field).flex_1().min_w_0())
                            .child(
                                ui::icon_button(
                                    ("run-input-pick", index),
                                    if directory {
                                        "folder-open"
                                    } else {
                                        "file-input"
                                    },
                                    "选择路径",
                                )
                                .on_click(cx.listener(
                                    move |_, _, window, cx| {
                                        Self::workbench_pick_parameter_path(
                                            picker.clone(),
                                            directory,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .into_any_element()
                    }
                    InputKind::MultiChoice => {
                        let field = field.clone();
                        let selected: Vec<String> = field
                            .read(cx)
                            .value()
                            .split(',')
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(str::to_string)
                            .collect();
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(4.))
                            .children(input.choices.iter().enumerate().map(
                                |(choice_index, choice)| {
                                    let active = selected.contains(choice);
                                    let mut next = selected.clone();
                                    if active {
                                        next.retain(|value| value != choice);
                                    } else {
                                        next.push(choice.clone());
                                    }
                                    let field = field.clone();
                                    div()
                                        .id(("run-input-multi", choice_index))
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(ui::tokens::border())
                                        .when(active, |d| d.bg(ui::tokens::accent_soft()))
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .child(choice.clone())
                                        .on_click(move |_, window, cx| {
                                            field.update(cx, |state, cx| {
                                                state.set_value(next.join(","), window, cx)
                                            });
                                        })
                                        .into_any_element()
                                },
                            ))
                            .into_any_element()
                    }
                    _ => TextInput::new(field).w_full().into_any_element(),
                };
            fields.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label(title))
                    .child(control)
                    .into_any_element(),
            );
        }
        let preview_rows: Vec<AnyElement> = preview
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                div()
                    .w_full()
                    .py(px(3.))
                    .text_size(px(11.))
                    .whitespace_normal()
                    .text_color(if row.error.is_some() {
                        theme_color(0xc33c46, 0xff858b)
                    } else {
                        theme_color(0x696d72, 0xa4a7ab)
                    })
                    .child(format!(
                        "{}  →  {}",
                        row.source.display(),
                        row.target
                            .as_deref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| row
                                .error
                                .clone()
                                .unwrap_or_else(|| "未变更".into()))
                    ))
                    .into_any_element()
            })
            .collect();
        ui::modal_scrim("workbench-run-dialog")
            .child(
                ui::dialog_panel()
                    .id("workbench-run-panel")
                    .children(ui::layout_probe("workbench-run-dialog"))
                    .when(preview_ready, |d| {
                        d.children(ui::layout_probe("workbench-run-ready"))
                    })
                    .w(px(640.))
                    .max_h(px(560.))
                    .flex()
                    .flex_col()
                    .child(ui::dialog_header(
                        if preview.is_some() {
                            "运行预览"
                        } else {
                            "运行流程 · 填写输入"
                        },
                        Some(format!("{flow_name} · {file_count} 个文件")),
                        Some(
                            ui::icon_button("workbench-run-close", "x", "关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_run_dialog = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .px(px(16.))
                            .py(px(10.))
                            .child(
                                div()
                                    .id("workbench-run-scroll")
                                    .size_full()
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .when(preview.is_none(), |d| d.children(fields))
                                    .when_some(preview, |d, rows| {
                                        let total = rows.len();
                                        let errors =
                                            rows.iter().filter(|row| row.error.is_some()).count();
                                        d.child(label(format!("共 {total} 项，{errors} 项有问题")))
                                            .children(preview_rows)
                                    }),
                            ),
                    )
                    .when_some(dialog.error.clone(), |d, error| {
                        d.child(
                            div()
                                .px(px(16.))
                                .pb(px(8.))
                                .text_size(px(11.))
                                .text_color(theme_color(0xc33c46, 0xff858b))
                                .child(error),
                        )
                    })
                    .child(ui::dialog_footer(
                        None,
                        vec![
                            ui::button("workbench-run-cancel", "取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_run_dialog = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                            div()
                                .children(ui::layout_probe("workbench-run-preview"))
                                .child(ui::button("workbench-run-preview", "预览变更").on_click(
                                    cx.listener(|this, _, _, cx| this.workbench_preview_run(cx)),
                                ))
                                .into_any_element(),
                            div()
                                .children(ui::layout_probe("workbench-run-confirm"))
                                .child(
                                    ui::primary_button("workbench-run-confirm", "play", "执行")
                                        .when(has_errors || !preview_ready, |d| {
                                            d.opacity(0.4).cursor_default()
                                        })
                                        .when(!has_errors && preview_ready, |d| {
                                            d.on_click(cx.listener(|this, _, _, cx| {
                                                this.workbench_execute_from_dialog(cx)
                                            }))
                                        }),
                                )
                                .into_any_element(),
                        ],
                    )),
            )
            .into_any_element()
    }

    fn render_workflow_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == self.workbench_selected.as_deref())
            .cloned()
        else {
            return div().into_any_element();
        };
        let flow_id = flow.id.clone();
        let steps = flow.steps.clone();
        let custom_action_menu = self.workbench_state.custom_actions.clone();
        let custom_action_menu_names = custom_action_menu
            .iter()
            .filter(|action| !is_builtin_action_id(&action.id))
            .map(|action| action.name.clone())
            .collect::<Vec<_>>();
        let selected_step = self.workbench_selected_step.clone();
        let selected_action = steps
            .iter()
            .find(|step| Some(step.id.as_str()) == selected_step.as_deref())
            .cloned();
        let parameter_help = selected_action
            .as_ref()
            .map(|step| step_parameter_help(step, &self.workbench_state.custom_actions))
            .unwrap_or_else(|| "选择一个步骤以编辑参数".into());

        let runtime_inputs_section = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(label(format!(
                        "运行期输入 · {} 个",
                        self.workbench_flow_input_rows.len()
                    )))
                    .child(div().flex_1())
                    .child(
                        ui::icon_button("workbench-flow-input-add", "plus", "添加运行期输入")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workbench_add_flow_input(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(150.))
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("workbench-flow-inputs-scroll")
                            .max_h(px(150.))
                            .scrollable(ScrollbarAxis::Vertical)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(self.workbench_flow_input_rows.iter().enumerate().map(
                                |(index, input)| {
                                    let kind = input.kind;
                                    let kinds = [
                                        InputKind::Text,
                                        InputKind::Number,
                                        InputKind::Boolean,
                                        InputKind::Choice,
                                    ];
                                    div()
                                        .w_full()
                                        .p(px(6.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(crate::workspace::line())
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(TextInput::new(&input.id).flex_1().min_w_0())
                                                .child(
                                                    TextInput::new(&input.label).flex_1().min_w_0(),
                                                )
                                                .child(
                                                    Button::new((
                                                        "workbench-flow-input-kind",
                                                        index,
                                                    ))
                                                    .label(input_kind_label(kind))
                                                    .popup_menu(move |mut menu, _, _| {
                                                        for candidate in kinds {
                                                            menu = menu.menu_with_check(
                                                                input_kind_label(candidate),
                                                                candidate == kind,
                                                                Box::new(
                                                                    WorkbenchSetFlowInputKind {
                                                                        index,
                                                                        kind: candidate,
                                                                    },
                                                                ),
                                                            );
                                                        }
                                                        menu
                                                    }),
                                                )
                                                .child(
                                                    gpui_component::checkbox::Checkbox::new((
                                                        "workbench-flow-input-required",
                                                        index,
                                                    ))
                                                    .checked(input.required)
                                                    .label("必填")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.workbench_toggle_flow_input_required(
                                                            index, cx,
                                                        );
                                                    })),
                                                )
                                                .child(
                                                    ui::icon_button(
                                                        ("workbench-flow-input-remove", index),
                                                        "trash-2",
                                                        "移除运行期输入",
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.workbench_remove_flow_input(index, cx);
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(label("默认"))
                                                .child(
                                                    TextInput::new(&input.default_value)
                                                        .flex_1()
                                                        .min_w_0(),
                                                )
                                                .child(label("提示"))
                                                .child(
                                                    TextInput::new(&input.placeholder)
                                                        .flex_1()
                                                        .min_w_0(),
                                                ),
                                        )
                                        .when(kind == InputKind::Choice, |d| {
                                            d.child(TextInput::new(&input.choices).w_full())
                                        })
                                        .into_any_element()
                                },
                            )),
                    ),
            );

        let step_rows = steps.iter().cloned().enumerate().map(|(index, step)| {
            let step_id = step.id.clone();
            let click_step_id = step_id.clone();
            let remove_id = step.id.clone();
            let up_id = step.id.clone();
            let down_id = step.id.clone();
            let active = selected_step.as_deref() == Some(step.id.as_str());
            div()
                .id(("workbench-editor-step", index))
                .w_full()
                .min_h(px(44.))
                .px(px(8.))
                .py(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(ui::metrics::RADIUS_CONTROL))
                .border_1()
                .border_color(gpui::transparent_black())
                .cursor(CursorStyle::OpenHand)
                .when(active, |d| {
                    d.bg(ui::tokens::accent_soft())
                        .border_color(ui::tokens::accent_line())
                })
                .child(ui::icon("grip", 13., ui::tokens::text_tertiary()))
                .child(
                    div()
                        .flex_none()
                        .size(px(20.))
                        .rounded(px(6.))
                        .bg(if active {
                            ui::tokens::raised()
                        } else {
                            ui::tokens::inset()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(ui::tokens::text_secondary())
                        .child(format!("{}", index + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_ellipsis()
                        .child(action_label(
                            &step.action_id,
                            &self.workbench_state.custom_actions,
                        )),
                )
                .when(!self.compact_layout, |d| {
                    d.child(
                        ui::icon_button(("editor-step-up", index), "arrow-up", "上移")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                            )
                            .on_click(cx.listener({
                                let flow_id = flow_id.clone();
                                move |this, _, _, cx| {
                                    this.workbench_move_step(&flow_id, &up_id, false, cx)
                                }
                            })),
                    )
                })
                .when(!self.compact_layout, |d| {
                    d.child(
                        ui::icon_button(("editor-step-down", index), "arrow-down", "下移")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                            )
                            .on_click(cx.listener({
                                let flow_id = flow_id.clone();
                                move |this, _, _, cx| {
                                    this.workbench_move_step(&flow_id, &down_id, true, cx)
                                }
                            })),
                    )
                })
                .child(
                    ui::icon_button(("editor-step-remove", index), "x", "移除动作")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener({
                            let flow_id = flow_id.clone();
                            move |this, _, _, cx| {
                                this.workbench_remove_step(&flow_id, &remove_id, cx)
                            }
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.workbench_select_step(&click_step_id, window, cx);
                }))
                .on_drag(
                    WorkbenchReorderDrag {
                        kind: WorkbenchReorderKind::Step(flow_id.clone()),
                        id: step_id.clone(),
                    },
                    |_drag, _, _, cx| cx.new(|_| WorkbenchDragPreview("移动动作".into())),
                )
                .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                    d.border_1().border_color(ui::tokens::accent())
                })
                .on_drop(cx.listener({
                    let target = step_id.clone();
                    let flow_id = flow_id.clone();
                    move |this, drag: &WorkbenchReorderDrag, _, cx| {
                        if drag.kind == WorkbenchReorderKind::Step(flow_id.clone()) {
                            this.workbench_reorder_step(&flow_id, &drag.id, &target, cx);
                        }
                    }
                }))
                .into_any_element()
        });
        let selected_parameters = if let Some(step) = selected_action {
            let fields = workflow_action_inputs(&step, &self.workbench_state.custom_actions)
                .into_iter()
                .enumerate()
                .map(|(input_index, input)| {
                    let field = self.workbench_parameter_inputs.get(&input.id).cloned();
                    let label_text =
                        format!("{}{}", input.label, if input.required { " *" } else { "" });
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label(label_text))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(match input.kind {
                                    InputKind::Choice => {
                                        let field = field.clone();
                                        let current = field
                                            .as_ref()
                                            .map(|field| field.read(cx).value().to_string())
                                            .unwrap_or_default();
                                        let button_label = if current.is_empty() {
                                            "选择...".to_string()
                                        } else {
                                            current.clone()
                                        };
                                        Button::new(("workbench-choice", input_index))
                                            .label(button_label)
                                            .popup_menu({
                                                let choices = input.choices.clone();
                                                let input_id = input.id.clone();
                                                move |mut menu, _, _| {
                                                    for value in &choices {
                                                        menu = menu.menu_with_check(
                                                            value.clone(),
                                                            value == &current,
                                                            Box::new(WorkbenchSetChoice {
                                                                input_id: input_id.clone(),
                                                                value: value.clone(),
                                                            }),
                                                        );
                                                    }
                                                    menu
                                                }
                                            })
                                            .into_any_element()
                                    }
                                    InputKind::MultiChoice => {
                                        let field = field.clone();
                                        let selected: Vec<String> = field
                                            .as_ref()
                                            .map(|field| {
                                                field
                                                    .read(cx)
                                                    .value()
                                                    .split(',')
                                                    .map(str::trim)
                                                    .filter(|value| !value.is_empty())
                                                    .map(str::to_string)
                                                    .collect()
                                            })
                                            .unwrap_or_default();
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(4.))
                                            .children(input.choices.iter().enumerate().map(
                                                |(choice_index, choice)| {
                                                    let active = selected.contains(choice);
                                                    let mut next = selected.clone();
                                                    if active {
                                                        next.retain(|value| value != choice);
                                                    } else {
                                                        next.push(choice.clone());
                                                    }
                                                    let field = field.clone();
                                                    div()
                                                        .id(("workbench-multi", choice_index))
                                                        .px(px(8.))
                                                        .py(px(2.))
                                                        .rounded(px(6.))
                                                        .border_1()
                                                        .border_color(ui::tokens::border())
                                                        .when(active, |d| {
                                                            d.bg(ui::tokens::accent_soft())
                                                        })
                                                        .cursor_pointer()
                                                        .text_size(px(11.))
                                                        .child(choice.clone())
                                                        .on_click(move |_, window, cx| {
                                                            if let Some(field) = &field {
                                                                field.update(cx, |state, cx| {
                                                                    state.set_value(
                                                                        next.join(","),
                                                                        window,
                                                                        cx,
                                                                    )
                                                                });
                                                            }
                                                        })
                                                        .into_any_element()
                                                },
                                            ))
                                            .into_any_element()
                                    }
                                    InputKind::Boolean => {
                                        let field = field.clone();
                                        let checked = field
                                            .as_ref()
                                            .is_some_and(|field| field.read(cx).value() == "true");
                                        div()
                                            .id(("workbench-boolean", input_index))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                gpui_component::checkbox::Checkbox::new((
                                                    "workbench-boolean-check",
                                                    input_index,
                                                ))
                                                .checked(checked)
                                                .label(if checked { "是" } else { "否" })
                                                .on_click(move |value, window, app| {
                                                    if let Some(field) = &field {
                                                        field.update(app, |input, cx| {
                                                            input.set_value(
                                                                value.to_string(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                    }
                                                }),
                                            )
                                            .into_any_element()
                                    }
                                    _ => ui::field(
                                        field
                                            .map(|field| TextInput::new(&field).w_full())
                                            .unwrap_or_else(|| {
                                                TextInput::new(&self.workbench_parameter_input)
                                                    .w_full()
                                            }),
                                    )
                                    .w(px(360.))
                                    .into_any_element(),
                                })
                                .when(input.kind == InputKind::Folder, |d| {
                                    d.child(
                                        ui::icon_button(
                                            ("workbench-editor-pick-folder", input_index),
                                            "folder-open",
                                            "选择目录",
                                        )
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.workbench_pick_destination(window, cx)
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(ui::layout_probe("workbench-editor-parameter-panel"))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(action_label(
                            &step.action_id,
                            &self.workbench_state.custom_actions,
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .scrollable(ScrollbarAxis::Vertical)
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui::tokens::text_tertiary())
                                .child("动作参数"),
                        )
                        .children(fields)
                        .children(ui::layout_probe("workbench-editor-parameter-fields"))
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .text_color(ui::tokens::text_tertiary())
                                .child(parameter_help),
                        ),
                )
                .child(
                    div().w_full().flex().justify_end().child(
                        ui::button("workbench-editor-save-parameter", "保存步骤参数").on_click(
                            cx.listener(|this, _, _, cx| this.workbench_save_parameter(cx)),
                        ),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(crate::workspace::muted())
                .child("选择左侧动作以编辑参数")
                .into_any_element()
        };

        div()
            .id("workbench-editor-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .px(px(16.))
            .bg(rgba(0x000000aa))
            .child(ui::dialog_entrance(
                "workbench-editor-entrance",
                ui::dialog_panel()
                    .id("workbench-editor-modal")
                    .children(ui::layout_probe("workbench-editor-modal"))
                    .w_full()
                    .max_w(px(1040.))
                    .h(px(if self.compact_layout { 470. } else { 620. }))
                    .max_h(px(if self.compact_layout { 500. } else { 640. }))
                    .child(ui::dialog_header(
                        "编辑自动化流程",
                        Some("步骤从上到下逐文件执行，可整行拖动调整顺序".into()),
                        Some(
                            ui::icon_button("workbench-editor-close", "x", "关闭编辑器")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_overlay(
                                        crate::overlays::Overlay::WorkflowEditor,
                                        cx,
                                    );
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .w(px(if self.compact_layout { 220. } else { 340. }))
                                    .flex_none()
                                    .min_h_0()
                                    .p(px(14.))
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .border_r_1()
                                    .border_color(crate::workspace::line())
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.))
                                                    .child(label("流程名称"))
                                                    .child(ui::field(
                                                        TextInput::new(&self.workbench_name_input)
                                                            .w_full(),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .w(px(if self.compact_layout {
                                                        90.
                                                    } else {
                                                        110.
                                                    }))
                                                    .flex_none()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.))
                                                    .child(label("并行度"))
                                                    .child(ui::field(
                                                        TextInput::new(
                                                            &self.workbench_parallelism_input,
                                                        )
                                                        .w_full(),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                gpui_component::checkbox::Checkbox::new(
                                                    "workbench-flow-requires-files",
                                                )
                                                .checked(flow.requires_files)
                                                .label("需要先选择文件对象")
                                                .on_click(cx.listener({
                                                    let flow_id = flow_id.clone();
                                                    move |this, _, _, cx| {
                                                        if let Some(flow) = this
                                                            .workbench_state
                                                            .workflows
                                                            .iter_mut()
                                                            .find(|flow| flow.id == flow_id)
                                                        {
                                                            flow.requires_files =
                                                                !flow.requires_files;
                                                        }
                                                        this.workbench_persist(cx);
                                                        cx.notify();
                                                    }
                                                })),
                                            )
                                            .child(label(format!(
                                                "运行期输入 {} 个",
                                                flow.runtime_inputs.len()
                                            ))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .line_height(px(16.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ui::tokens::text_tertiary())
                                            .child("执行顺序 · 拖动整行调整"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_hidden()
                                            .children(ui::layout_probe(
                                                "workbench-editor-step-list",
                                            ))
                                            .child(
                                                div()
                                                    .size_full()
                                                    .min_h_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .scrollable(ScrollbarAxis::Vertical)
                                                    .children(step_rows),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.))
                                            .children(workbench_add_action_controls(
                                                "workbench-editor-add-action",
                                                selected_step.as_deref().and_then(|id| {
                                                    steps.iter().position(|step| step.id == id)
                                                }),
                                                &custom_action_menu_names,
                                                self.compact_layout,
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .p(px(18.))
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(selected_parameters)
                                    .child(runtime_inputs_section),
                            ),
                    )
                    .child(
                        div()
                            .children(ui::layout_probe("workbench-editor-footer"))
                            .w_full()
                            .px(px(20.))
                            .py(px(12.))
                            .flex()
                            .justify_end()
                            .gap_2()
                            .border_t_1()
                            .border_color(crate::workspace::line())
                            .child(ui::button("workbench-editor-cancel", "取消").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.close_overlay(
                                        crate::overlays::Overlay::WorkflowEditor,
                                        cx,
                                    );
                                    cx.notify();
                                }),
                            ))
                            .child(
                                ui::primary_button("workbench-editor-save", "save", "保存流程")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let name = this
                                            .workbench_name_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_string();
                                        let parallelism = this
                                            .workbench_parallelism_input
                                            .read(cx)
                                            .value()
                                            .parse::<usize>()
                                            .ok();
                                        if name.is_empty() {
                                            this.show_toast("流程名称不能为空", true, cx);
                                            return;
                                        }
                                        let Some(parallelism) =
                                            parallelism.filter(|value| (1..=32).contains(value))
                                        else {
                                            this.show_toast("并行度应为 1 到 32", true, cx);
                                            return;
                                        };
                                        let runtime_inputs =
                                            this.workbench_flow_inputs_from_editor(cx);
                                        let action_ids: HashSet<&str> = this
                                            .workbench_state
                                            .custom_actions
                                            .iter()
                                            .map(|action| action.id.as_str())
                                            .chain(builtin_action_ids())
                                            .collect();
                                        if let Some(flow) = this
                                            .workbench_state
                                            .workflows
                                            .iter_mut()
                                            .find(|flow| flow.id == flow_id)
                                        {
                                            flow.name = name;
                                            flow.parallelism = parallelism;
                                            flow.runtime_inputs = runtime_inputs;
                                            if let Err(error) = validate_workflow(flow, &action_ids)
                                            {
                                                this.show_toast(
                                                    &format!("流程定义无效：{error:#}"),
                                                    true,
                                                    cx,
                                                );
                                                return;
                                            }
                                        }
                                        this.workbench_persist(cx);
                                        this.close_overlay(
                                            crate::overlays::Overlay::WorkflowEditor,
                                            cx,
                                        );
                                        cx.notify();
                                    })),
                            ),
                    ),
            ))
            .into_any_element()
    }

    fn render_action_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let actions = self.workbench_action_library_items();
        let selected = self.workbench_action_selected_id.clone();
        let selected_action = selected
            .as_deref()
            .and_then(|id| actions.iter().find(|action| action.id == id))
            .cloned();
        let selected_builtin = selected.as_deref().is_some_and(is_builtin_action_id);
        let selected_builtin_modified = selected_builtin
            && selected.as_deref().is_some_and(|id| {
                self.workbench_state
                    .custom_actions
                    .iter()
                    .any(|action| action.id == id)
            });
        ui::modal_scrim("workbench-action-library-overlay").child(ui::dialog_entrance(
                "workbench-action-entrance",
                ui::dialog_panel()
                    .id("workbench-action-library")
                    .children(ui::layout_probe("workbench-action-library"))
                    .w_full()
                    .max_w(px(1080.))
                    .h(px(if self.compact_layout { 484. } else { 640. }))
                    .max_h(px(if self.compact_layout { 500. } else { 640. }))
                    .child(ui::dialog_header(
                        "动作库",
                        Some("执行行为由动作定义里的实现决定；内置动作固定执行代码，自定义动作可在重命名/移动/复制之间选择模板。".into()),
                        Some(
                            ui::icon_button("workbench-action-close", "x", "关闭动作库")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_overlay(crate::overlays::Overlay::ActionLibrary, cx);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .when(self.compact_layout, |d| d.flex_col())
                            .when(!self.compact_layout, |d| d.flex_row())
                            .child(
                                div()
                                    .w(px(220.))
                                    .when(self.compact_layout, |d| d.w_full().max_h(px(150.)))
                                    .flex_none()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .border_r_1()
                                    .border_color(crate::workspace::line())
                                    .children(ui::layout_probe("workbench-action-list"))
                                    .child(
                                        div()
                                            .p(px(10.))
                                            .flex()
                                            .gap_1()
                                            .child(ui::icon_button("workbench-action-new", "plus", "新建动作").on_click(cx.listener(
                                                |this, _, window, cx| this.workbench_open_action_library(window, cx),
                                            )))
                                            .child(ui::icon_button("workbench-action-import", "file-input", "导入动作包").on_click(cx.listener(|this, _, window, cx| this.workbench_import_action(window, cx))))
                                            .when(selected.is_some() && !selected_builtin, |d| d.child(ui::icon_button("workbench-action-export", "file-output", "导出动作包").on_click(cx.listener(|this, _, window, cx| this.workbench_export_action(window, cx)))))
                                            .when(selected_builtin_modified, |d| d.child(ui::icon_button("workbench-action-reset", "rotate-ccw", "恢复内置默认值").on_click(cx.listener(|this, _, window, cx| this.workbench_restore_builtin_action(window, cx))))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .scrollable(ScrollbarAxis::Vertical)
                                            .children(actions.iter().map(|action| {
                                                let id = action.id.clone();
                                                div()
                                                    .id(SharedString::from(format!("action-{}", action.id)))
                                                    .w_full()
                                                    .px(px(12.))
                                                    .py(px(8.))
                                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
                                                    .when(selected.as_deref() == Some(action.id.as_str()), |d| d.bg(ui::tokens::accent_soft()))
                                                    .hover(|d| d.bg(ui::tokens::subtle()))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                                    .child(div().text_size(px(13.)).line_height(px(18.)).text_ellipsis().child(action.name.clone()))
                                                    .child(div().text_size(px(11.)).line_height(px(15.)).text_color(ui::tokens::text_tertiary()).text_ellipsis().child(format!("{} · {} · v{}", action.id, action_execution_status(action), action.version)))
                                                    .on_click(cx.listener(move |this, _, window, cx| this.workbench_select_action(&id, window, cx)))
                                                    .into_any_element()
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .p(px(14.))
                                    .flex()
                                    .flex_col()
                                    .children(ui::layout_probe("workbench-action-editor"))
                                    .child(div().w_full().flex_1().min_h_0().children(ui::layout_probe("workbench-action-scroll")).child(
                                        div().w_full().h_full().min_h_0().scrollable(ScrollbarAxis::Vertical).flex().flex_col().gap_2()
                                        .child(action_design_block("1", "基本信息", "动作标题与作用目标；标题会出现在动作库和流程步骤里。"))
                                        .child(label("动作名称"))
                                        .child(TextInput::new(&self.workbench_action_name_input).w_full())
                                        .child(div().flex().items_center().gap_2()
                                            .child(label("作用目标"))
                                            .child(Button::new("workbench-action-target").label(self.workbench_action_target.label()).popup_menu({
                                                let selected = self.workbench_action_target;
                                                move |mut menu, _, _| {
                                                    for target in ActionTarget::ALL {
                                                        menu = menu.menu_with_check(target.label(), target == selected, Box::new(WorkbenchSetActionTarget { target }));
                                                    }
                                                    menu
                                                }
                                            }))
                                        )
                                        .child(action_design_block("2", "执行实现", "设计者写好的执行内容；脚本在沙箱中运行，只返回指令。"))
                                        .when(selected_builtin, |d| d
                                            .child(label("执行实现（内置，不可编辑）"))
                                            .child(label(selected_action.as_ref().map(|action| action.implementation.description()).unwrap_or_default())))
                                        .when(
                                            !selected_builtin
                                                && selected_action.as_ref().is_some_and(|action| {
                                                    action.implementation
                                                        == ActionImplementation::Unsupported
                                                        && !action.code.trim().is_empty()
                                                }),
                                            |d| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(label("检测到旧版脚本动作，可转换为脚本实现后继续使用"))
                                                        .child(
                                                            ui::button(
                                                                "workbench-action-convert",
                                                                "转为脚本动作",
                                                            )
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.workbench_convert_legacy_action(
                                                                        window, cx,
                                                                    )
                                                                },
                                                            )),
                                                        ),
                                                )
                                            },
                                        )
                                        .when(!selected_builtin, |d| {
                                            let kind = self.workbench_action_kind;
                                            d.child(div().flex().items_center().gap_2()
                                                    .child(label("执行实现"))
                                                    .child(Button::new("workbench-action-kind").label(kind.label()).popup_menu(move |mut menu, _, _| {
                                                        for candidate in ImplementationKind::ALL {
                                                            menu = menu.menu_with_check(candidate.label(), candidate == kind, Box::new(WorkbenchSetActionKind { kind: candidate }));
                                                        }
                                                        menu
                                                    })))
                                                .when(kind == ImplementationKind::Script, |d| {
                                                    d.child(label("执行脚本（沙箱运行，返回 { kind: rename|copy|move|skip } 指令）"))
                                                        .child(TextInput::new(&self.workbench_action_script_input).w_full().h(px(200.)))
                                                        .child(label("可用 item（路径/标签/inputs）与 input（本步骤参数）；宿主负责路径校验与落盘，脚本不能直接读写文件。"))
                                                })
                                                .when(kind != ImplementationKind::Script, |d| {
                                                    d.child(label(format!("{}（可用标签变量和 {{param:参数ID}}；运行期输入用 {{input:ID}}）", kind.template_label())))
                                                        .child(TextInput::new(&self.workbench_action_template_input).w_full())
                                                })
                                        })
                                        .child(action_design_block("3", "自定义参数", "定义用户运行时需要填写的表单：标签、类型、默认值、必填与提示。"))
                                        .child(div().flex().items_center().gap_2()
                                            .child(label("可配置参数"))
                                            .child(div().flex_1())
                                            .when(!selected_builtin, |d| d.child(ui::icon_button("workbench-action-input-add", "plus", "添加参数").on_click(cx.listener(|this, _, window, cx| this.workbench_add_action_input(window, cx)))))
                                        )
                                        .children(self.workbench_action_input_rows.iter().enumerate().map(|(index, input)| {
                                            let kind = input.kind;
                                            let choices = [InputKind::Text, InputKind::Number, InputKind::Boolean, InputKind::File, InputKind::Folder, InputKind::Choice, InputKind::MultiChoice];
                                            div().w_full().p(px(7.)).rounded(px(6.)).border_1().border_color(crate::workspace::line()).flex().flex_col().gap_1()
                                                .child(div().flex().items_center().gap_1()
                                                    .when(selected_builtin, |d| d.child(label(format!("{} · {}", input.id.read(cx).value(), input_kind_label(kind))).flex_1().min_w_0()))
                                                    .when(!selected_builtin, |d| d.child(TextInput::new(&input.id).flex_1().min_w_0()))
                                                    .child(TextInput::new(&input.label).flex_1().min_w_0())
                                                    .when(!selected_builtin, |d| d.child(Button::new(("workbench-action-input-kind", index)).label(input_kind_label(kind)).popup_menu(move |mut menu, _, _| {
                                                        for candidate in choices {
                                                            menu = menu.menu_with_check(input_kind_label(candidate), candidate == kind, Box::new(WorkbenchSetActionInputKind { index, kind: candidate }));
                                                        }
                                                        menu
                                                    })))
                                                    .when(!selected_builtin, |d| d.child(ui::icon_button(("workbench-action-input-remove", index), "trash-2", "移除参数").on_click(cx.listener(move |this, _, _, cx| this.workbench_remove_action_input(index, cx)))))
                                                )
                                                .child(div().flex().items_center().gap_1()
                                                    .child(label("默认值"))
                                                    .child(TextInput::new(&input.default_value).flex_1().min_w_0())
                                                    .child(label("提示"))
                                                    .child(TextInput::new(&input.placeholder).flex_1().min_w_0())
                                                )
                                                .when(kind == InputKind::Choice, |d| d.child(TextInput::new(&input.choices).w_full()))
                                                .child(gpui_component::checkbox::Checkbox::new(("workbench-action-input-required", index)).checked(input.required).label("必填").on_click(cx.listener(move |this, _, _, cx| this.workbench_toggle_action_input_required(index, cx))))
                                                .into_any_element()
                                        }))
                                        .child(label("参数依次为：标识 · 显示名称 · 类型；默认值与提示显示在流程参数表单中，选项用 | 分隔。"))
                                        .child(action_design_block("4", "表单预览", "保存后流程编辑器按这些定义直接生成控件，用户不需要看脚本或 JSON。"))
                                        .child({
                                            let mut preview = div().w_full().flex().flex_col().gap_1();
                                            for input in &self.workbench_action_input_rows {
                                                let kind = input.kind;
                                                let required = if input.required { " *" } else { "" };
                                                preview = preview.child(
                                                    div()
                                                        .w_full()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.))
                                                        .child(
                                                            div()
                                                                .w(px(120.))
                                                                .flex_none()
                                                                .text_ellipsis()
                                                                .text_size(px(11.))
                                                                .child(format!(
                                                                    "{}{}",
                                                                    input.label.read(cx).value(),
                                                                    required
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .text_color(ui::tokens::text_tertiary())
                                                                .child(input_kind_label(kind)),
                                                        ),
                                                );
                                            }
                                            preview
                                        })
                                        .child(div().max_h(px(64.)).text_size(px(11.)).text_color(ui::tokens::text_tertiary()).child(self.workbench_action_test_result.clone()))
                                    )
                                    )
                            )
                            )
                            .child(ui::dialog_footer(
                                Some(self.workbench_action_test_result.clone()),
                                vec![

                                    ui::primary_button(
                                        "workbench-action-validate",
                                        "check",
                                        "校验并保存",
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workbench_save_action(window, cx)
                                    }))
                                    .into_any_element(),
                                ],
                            ))))
            .into_any_element()
    }

    fn workbench_persist(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = save_state(&self.workbench_state) {
            self.show_toast(&format!("工作台保存失败：{error}"), true, cx);
        }
    }

    fn workbench_open_action_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_overlay(crate::overlays::Overlay::ActionLibrary, cx);
        self.workbench_action_selected_id = None;
        self.workbench_action_target = ActionTarget::AudioFile;
        self.workbench_action_input_rows.clear();
        self.workbench_action_name_input
            .update(cx, |input, cx| input.set_value("新动作", window, cx));
        self.workbench_action_manifest_input
            .update(cx, |input, cx| {
                input.set_value(
                    serde_json::to_string_pretty(&action_manifest_template()).unwrap_or_default(),
                    window,
                    cx,
                )
            });
        self.workbench_action_kind = ImplementationKind::Rename;
        self.workbench_action_template_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.workbench_action_test_result.clear();
        cx.notify();
    }

    /// Legacy v1 actions only shipped a `code` blob. Offering a one-click
    /// conversion keeps them useful without pretending the old contract is
    /// executable.
    fn workbench_convert_legacy_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.workbench_action_selected_id.clone() else {
            return;
        };
        let code = self
            .workbench_state
            .custom_actions
            .iter()
            .find(|action| action.id == id)
            .map(|action| action.code.clone())
            .unwrap_or_default();
        self.workbench_action_kind = ImplementationKind::Script;
        let scripted = if code.trim().is_empty() {
            script_template()
        } else {
            code
        };
        self.workbench_action_script_input
            .update(cx, |input, cx| input.set_value(scripted, window, cx));
        self.show_toast("已填入脚本实现，请检查返回值后保存", false, cx);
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
        self.workbench_action_target = action.target;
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
        self.workbench_action_input_rows = action
            .inputs
            .iter()
            .map(|input| Self::action_input_editor(input, window, cx))
            .collect();
        let (kind, template) = ImplementationKind::from_implementation(&action.implementation);
        self.workbench_action_kind = kind;
        if kind == ImplementationKind::Script {
            self.workbench_action_script_input.update(cx, |input, cx| {
                input.set_value(template.clone(), window, cx)
            });
        }
        self.workbench_action_template_input
            .update(cx, |input, cx| input.set_value(template, window, cx));
        self.workbench_action_test_result.clear();
        cx.notify();
    }

    fn workbench_save_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = serde_json::from_str::<CustomAction>(
            self.workbench_action_manifest_input
                .read(cx)
                .value()
                .as_ref(),
        );
        let mut action = match parsed {
            Ok(action) => action,
            Err(error) => {
                self.show_toast(&format!("动作定义 JSON 无效：{error}"), true, cx);
                return;
            }
        };
        action.name = self
            .workbench_action_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        action.target = self.workbench_action_target;
        action.inputs = self.workbench_action_inputs_from_editor(cx);
        if let Some(selected) = self.workbench_action_selected_id.as_deref()
            && selected != action.id
        {
            self.show_toast("动作 ID 是流程引用标识，不能直接修改", true, cx);
            return;
        }
        if let Some(default) = builtin_action_definition(&action.id) {
            let same_runtime_schema = action.inputs.len() == default.inputs.len()
                && action
                    .inputs
                    .iter()
                    .zip(&default.inputs)
                    .all(|(edited, fixed)| edited.id == fixed.id && edited.kind == fixed.kind);
            if !same_runtime_schema {
                self.show_toast("内置动作的参数 ID 和类型由执行器固定，不能修改", true, cx);
                return;
            }
            action.code = default.code;
            action.implementation_hash = default.implementation_hash;
        } else {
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
                self.show_toast("执行实现不能为空", true, cx);
                return;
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
        if let Err(error) = validate_action(&action) {
            self.show_toast(&format!("动作定义无效：{error}"), true, cx);
            return;
        }
        if let Some(index) =
            self.workbench_state.custom_actions.iter().position(|item| {
                Some(item.id.as_str()) == self.workbench_action_selected_id.as_deref()
            })
        {
            if action.id
                != self
                    .workbench_action_selected_id
                    .as_deref()
                    .unwrap_or_default()
            {
                self.show_toast("动作 ID 是流程引用标识，不能直接修改", true, cx);
                return;
            }
            self.workbench_state.custom_actions[index] = action.clone();
            for flow in &mut self.workbench_state.workflows {
                for step in &mut flow.steps {
                    if step.action_id != action.id {
                        continue;
                    }
                    step.parameters
                        .retain(|key, _| action.inputs.iter().any(|input| input.id == *key));
                    for input in &action.inputs {
                        let valid = step
                            .parameters
                            .get(&input.id)
                            .is_some_and(|value| action_input_value_valid(input, value));
                        if !valid {
                            step.parameters.remove(&input.id);
                            if let Some(default) = action_input_default(input) {
                                step.parameters.insert(input.id.clone(), default);
                            }
                        }
                    }
                    step.action_version = action.version.clone();
                }
            }
        } else if let Some(existing) = self
            .workbench_state
            .custom_actions
            .iter()
            .find(|item| item.id == action.id)
        {
            if existing != &action {
                self.show_toast("已有相同动作 ID；请先选择并编辑该动作", true, cx);
                return;
            }
        } else {
            self.workbench_state.custom_actions.push(action.clone());
            self.workbench_action_selected_id = Some(action.id);
        }
        self.workbench_persist(cx);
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
            let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            entity.update(cx, |state, cx| state.set_value(value, window, cx));
            entity
        }
        ActionInputEditor {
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
            choices: make_input("选项以 | 分隔", input.choices.join(" | "), window, cx),
            kind: input.kind,
            required: input.required,
        }
    }

    fn workbench_action_inputs_from_editor(&self, cx: &App) -> Vec<ActionInput> {
        self.workbench_action_input_rows
            .iter()
            .map(|input| ActionInput {
                id: input.id.read(cx).value().trim().to_string(),
                label: input.label.read(cx).value().trim().to_string(),
                kind: input.kind,
                required: input.required,
                default_value: nonempty_input(input.default_value.read(cx).value().as_ref()),
                placeholder: nonempty_input(input.placeholder.read(cx).value().as_ref()),
                choices: if input.kind == InputKind::Choice {
                    input
                        .choices
                        .read(cx)
                        .value()
                        .split('|')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect()
                } else {
                    Vec::new()
                },
            })
            .collect()
    }

    fn workbench_add_action_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.workbench_action_input_rows.len() + 1;
        let input = ActionInput {
            id: format!("parameter_{index}"),
            label: format!("参数 {index}"),
            kind: InputKind::Text,
            required: false,
            default_value: None,
            placeholder: Some("请输入内容".into()),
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

    pub(crate) fn workbench_set_action_input_kind(
        &mut self,
        index: usize,
        kind: InputKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.workbench_action_input_rows.get_mut(index) {
            input.kind = kind;
            cx.notify();
        }
    }

    fn workbench_toggle_action_input_required(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(input) = self.workbench_action_input_rows.get_mut(index) {
            input.required = !input.required;
            cx.notify();
        }
    }

    fn workbench_flow_inputs_from_editor(&self, cx: &App) -> Vec<ActionInput> {
        self.workbench_flow_input_rows
            .iter()
            .map(|input| ActionInput {
                id: input.id.read(cx).value().trim().to_string(),
                label: input.label.read(cx).value().trim().to_string(),
                kind: input.kind,
                required: input.required,
                default_value: nonempty_input(input.default_value.read(cx).value().as_ref()),
                placeholder: nonempty_input(input.placeholder.read(cx).value().as_ref()),
                choices: if input.kind == InputKind::Choice {
                    input
                        .choices
                        .read(cx)
                        .value()
                        .split('|')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect()
                } else {
                    Vec::new()
                },
            })
            .collect()
    }

    fn workbench_add_flow_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.workbench_flow_input_rows.len() + 1;
        let input = ActionInput {
            id: format!("input_{index}"),
            label: format!("输入 {index}"),
            kind: InputKind::Text,
            required: false,
            default_value: None,
            placeholder: Some("运行时填写".into()),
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
    fn workbench_pick_parameter_path(
        field: Entity<InputState>,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = if directory {
            crate::folder_dialog::build(window)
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

    pub(crate) fn workbench_load_flow_inputs(
        &mut self,
        flow: &Workflow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workbench_flow_input_rows = flow
            .runtime_inputs
            .iter()
            .map(|input| Self::action_input_editor(input, window, cx))
            .collect();
    }

    fn workbench_export_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .workbench_action_selected_id
            .as_deref()
            .is_some_and(is_builtin_action_id)
        {
            return;
        }
        let Some(action) = self.workbench_action_selected_id.as_deref().and_then(|id| {
            self.workbench_state
                .custom_actions
                .iter()
                .find(|item| item.id == id)
                .cloned()
        }) else {
            self.show_toast("先选择一个已保存的动作", false, cx);
            return;
        };
        let bytes = match encode_action_package(&action) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.show_toast(&format!("动作无法导出：{error}"), true, cx);
                return;
            }
        };
        let dialog = crate::folder_dialog::build(window)
            .set_file_name(format!("{}.mdaction.zip", action.id));
        cx.spawn(async move |this, cx| {
            let result = if let Some(file) = dialog.save_file().await {
                std::fs::write(file.path(), bytes).map_err(anyhow::Error::from)
            } else {
                Ok(())
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.show_toast("动作包已导出", false, cx),
                Err(error) => this.show_toast(&format!("动作包导出失败：{error}"), true, cx),
            });
        })
        .detach();
    }

    fn workbench_restore_builtin_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.workbench_action_selected_id.clone() else {
            return;
        };
        if !is_builtin_action_id(&id) {
            return;
        }
        self.workbench_state
            .custom_actions
            .retain(|action| action.id != id);
        self.workbench_persist(cx);
        self.workbench_select_action(&id, window, cx);
        self.workbench_action_test_result = "已恢复内置默认值".into();
        cx.notify();
    }

    fn workbench_import_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window).add_filter("MusicDesk 动作", &["zip"]);
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let imported = if let Some(file) = dialog.pick_file().await {
                runtime
                    .spawn_blocking(move || {
                        let bytes = std::fs::read(file.path())?;
                        decode_action_package(&bytes)
                    })
                    .await
                    .ok()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(result) = imported {
                    match result {
                        Ok(action) => {
                            if let Some(existing) = this
                                .workbench_state
                                .custom_actions
                                .iter()
                                .find(|item| item.id == action.id)
                            {
                                if existing.version == action.version
                                    && existing.implementation_hash == action.implementation_hash
                                {
                                    this.show_toast("该动作版本已安装", false, cx);
                                } else {
                                    this.workbench_pending_action_import = Some(action);
                                }
                            } else {
                                this.workbench_pending_action_import = Some(action);
                            }
                        }
                        Err(error) => {
                            this.show_toast(&format!("动作包导入失败：{error}"), true, cx)
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_action_import_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(incoming) = self.workbench_pending_action_import.as_ref() else {
            return div().into_any_element();
        };
        let existing = self
            .workbench_state
            .custom_actions
            .iter()
            .find(|item| item.id == incoming.id);
        let title = if existing.is_some() {
            "审阅动作更新"
        } else {
            "审阅动作安装"
        };
        let version = existing
            .map(|item| format!("{} → {}", item.version, incoming.version))
            .unwrap_or_else(|| incoming.version.clone());
        let permissions = existing
            .map(|item| {
                let removed = item
                    .permissions
                    .iter()
                    .filter(|permission| !incoming.permissions.contains(permission))
                    .map(|permission| permission.label())
                    .collect::<Vec<_>>();
                let added = incoming
                    .permissions
                    .iter()
                    .filter(|permission| !item.permissions.contains(permission))
                    .map(|permission| permission.label())
                    .collect::<Vec<_>>();
                format!(
                    "移除：{}；新增：{}",
                    if removed.is_empty() {
                        "无".into()
                    } else {
                        removed.join("、")
                    },
                    if added.is_empty() {
                        "无".into()
                    } else {
                        added.join("、")
                    }
                )
            })
            .unwrap_or_else(|| {
                format!(
                    "声明权限：{}",
                    if incoming.permissions.is_empty() {
                        "无".into()
                    } else {
                        incoming
                            .permissions
                            .iter()
                            .map(|permission| permission.label())
                            .collect::<Vec<_>>()
                            .join("、")
                    }
                )
            });
        ui::modal_scrim("workbench-action-import-review")
            .children(ui::layout_probe("workbench-action-import-review"))
            .child(ui::dialog_entrance(
                "workbench-action-import-entrance",
                ui::dialog_panel()
                    .w_full()
                    .max_w(px(480.))
                    .child(ui::dialog_header(
                        title,
                        Some(format!("{} · {}", incoming.name, incoming.id)),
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
                            .px(px(20.))
                            .py(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(format!("版本：{version}")))
                            .child(label(format!("{}\n{permissions}", incoming.license)))
                            .child(label("安装后会保存动作源码；自定义脚本执行器尚未启用。")),
                    )
                    .child(ui::dialog_footer(
                        Some("导入前请核对来源与权限声明".into()),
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
                                if existing.is_some() {
                                    "替换动作"
                                } else {
                                    "安装动作"
                                },
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workbench_confirm_action_import(window, cx)
                            }))
                            .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }

    fn workbench_confirm_action_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.workbench_pending_action_import.take() else {
            return;
        };
        let id = action.id.clone();
        if let Some(existing) = self
            .workbench_state
            .custom_actions
            .iter_mut()
            .find(|item| item.id == id)
        {
            *existing = action;
        } else {
            self.workbench_state.custom_actions.push(action);
        }
        self.workbench_action_selected_id = Some(id.clone());
        self.workbench_persist(cx);
        self.workbench_select_action(&id, window, cx);
        self.show_toast("动作包已安装", false, cx);
    }

    fn render_flow_import_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(bundle) = self.workbench_pending_flow_import.as_ref() else {
            return div().into_any_element();
        };
        let actions = bundle
            .custom_actions
            .iter()
            .filter(|incoming| {
                !self
                    .workbench_state
                    .custom_actions
                    .iter()
                    .any(|installed| installed.id == incoming.id)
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
                    "{} · {} · {} · {}\n{}",
                    action.name, action.id, action.version, action.license, permissions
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
                            .child(label("包含的动作"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .child(label(action_summary)),
                            ),
                    )
                    .child(ui::dialog_footer(
                        Some("已有同 ID 动作不会被替换".into()),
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
                                "安装并导入",
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.workbench_confirm_flow_import(cx)
                                }),
                            )
                            .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }

    fn workbench_confirm_flow_import(&mut self, cx: &mut Context<Self>) {
        let Some(bundle) = self.workbench_pending_flow_import.take() else {
            return;
        };
        for action in bundle.custom_actions {
            if !self
                .workbench_state
                .custom_actions
                .iter()
                .any(|installed| installed.id == action.id)
            {
                self.workbench_state.custom_actions.push(action);
            }
        }
        for mut flow in bundle.workflows {
            if self
                .workbench_state
                .workflows
                .iter()
                .any(|existing| existing.id == flow.id)
            {
                flow.id = new_id();
            }
            self.workbench_selected = Some(flow.id.clone());
            self.workbench_state.workflows.push(flow);
        }
        self.workbench_persist(cx);
        self.show_toast("流程包已导入", false, cx);
        cx.notify();
    }

    pub(crate) fn workbench_add_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flow = Workflow::default();
        self.workbench_selected = Some(flow.id.clone());
        self.workbench_selected_step = None;
        self.open_overlay(crate::overlays::Overlay::WorkflowEditor, cx);
        let flow_for_inputs = flow.clone();
        self.workbench_state.workflows.push(flow);
        self.workbench_load_flow_inputs(&flow_for_inputs, window, cx);
        self.workbench_name_input
            .update(cx, |input, cx| input.set_value("新建流程", window, cx));
        self.workbench_parallelism_input
            .update(cx, |input, cx| input.set_value("2", window, cx));
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn workbench_add_selected_action(
        &mut self,
        index: usize,
        insert_at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flow_id) = self.workbench_selected.clone() else {
            return;
        };
        let action_id = match index {
            0 => "musicdesk.rename_file".to_string(),
            1 => "musicdesk.copy_file".to_string(),
            2 => "musicdesk.move_file".to_string(),
            custom => match self
                .workbench_state
                .custom_actions
                .iter()
                .filter(|action| !is_builtin_action_id(&action.id))
                .nth(custom.saturating_sub(3))
            {
                Some(action) => action.id.clone(),
                None => return,
            },
        };
        self.workbench_add_step(&flow_id, &action_id, insert_at, window, cx);
    }

    fn workbench_add_step(
        &mut self,
        flow_id: &str,
        action_id: &str,
        insert_at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut added_id = None;
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            let mut parameters = serde_json::Map::new();
            match action_id {
                "musicdesk.rename_file" => {
                    parameters.insert("pattern".into(), "{title}-{artist}.{ext}".into());
                }
                "musicdesk.move_file" | "musicdesk.copy_file" => {
                    parameters.insert("destination".into(), String::new().into());
                }
                _ => {}
            }
            if let Some(action) = self
                .workbench_state
                .custom_actions
                .iter()
                .find(|action| action.id == action_id)
            {
                for input in &action.inputs {
                    if let Some(default) = action_input_default(input) {
                        parameters.insert(input.id.clone(), default);
                    }
                }
            }
            let step = WorkflowStep {
                action_id: action_id.into(),
                action_version: self
                    .workbench_state
                    .custom_actions
                    .iter()
                    .find(|action| action.id == action_id)
                    .map(|action| action.version.clone())
                    .unwrap_or_default(),
                parameters,
                ..Default::default()
            };
            let index = step_insertion_index(flow.steps.len(), insert_at);
            added_id = Some(step.id.clone());
            flow.steps.insert(index, step);
        }
        self.workbench_selected_step = added_id.clone();
        self.workbench_preview.clear();
        self.workbench_persist(cx);
        if let Some(step_id) = added_id {
            self.workbench_select_step(&step_id, window, cx);
        }
        cx.notify();
    }

    fn workbench_remove_step(&mut self, flow_id: &str, step_id: &str, cx: &mut Context<Self>) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
        {
            flow.steps.retain(|step| step.id != step_id);
        }
        if self.workbench_selected_step.as_deref() == Some(step_id) {
            self.workbench_selected_step = None;
        }
        self.workbench_preview.clear();
        self.workbench_persist(cx);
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
        self.workbench_parameter_inputs.clear();
        for input in workflow_action_inputs(&step, &self.workbench_state.custom_actions) {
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
            let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            entity.update(cx, |state, cx| state.set_value(initial, window, cx));
            self.workbench_parameter_inputs.insert(input.id, entity);
        }
        cx.notify();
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
        self.workbench_preview.clear();
        self.workbench_persist(cx);
        cx.notify();
    }

    fn workbench_reorder_flow(&mut self, source: &str, target: &str, cx: &mut Context<Self>) {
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
        if let (Some(from), Some(to)) = (from, to)
            && reorder_item(&mut self.workbench_state.workflows, from, to)
        {
            self.workbench_persist(cx);
            cx.notify();
        }
    }

    fn workbench_reorder_step(
        &mut self,
        flow_id: &str,
        source: &str,
        target: &str,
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
            if let (Some(from), Some(to)) = (from, to)
                && reorder_item(&mut flow.steps, from, to)
            {
                self.workbench_persist(cx);
                cx.notify();
            }
        }
    }

    fn workbench_save_parameter(&mut self, cx: &mut Context<Self>) {
        let Some(flow_id) = self.workbench_selected.as_deref() else {
            return;
        };
        let Some(step_id) = self.workbench_selected_step.as_deref() else {
            return;
        };
        let Some(current_step) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
            .cloned()
        else {
            return;
        };
        let mut parameters = serde_json::Map::new();
        for input in workflow_action_inputs(&current_step, &self.workbench_state.custom_actions) {
            let text = self
                .workbench_parameter_inputs
                .get(&input.id)
                .map(|field| field.read(cx).value().to_string())
                .unwrap_or_default();
            if text.trim().is_empty() && !input.required {
                continue;
            }
            let value = match input.kind {
                InputKind::Text | InputKind::File | InputKind::Folder | InputKind::Choice => {
                    serde_json::Value::String(text)
                }
                InputKind::Number => match text.trim().parse::<f64>() {
                    Ok(value) if value.is_finite() => serde_json::json!(value),
                    _ => {
                        self.show_toast(&format!("参数 {} 必须是数字", input.label), true, cx);
                        return;
                    }
                },
                InputKind::MultiChoice => serde_json::Value::Array(
                    text.split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(|value| serde_json::Value::String(value.to_string()))
                        .collect(),
                ),
                InputKind::Boolean => match text.trim().parse::<bool>() {
                    Ok(value) => serde_json::Value::Bool(value),
                    _ => {
                        self.show_toast(
                            &format!("参数 {} 必须为 true 或 false", input.label),
                            true,
                            cx,
                        );
                        return;
                    }
                },
            };
            parameters.insert(input.id, value);
        }
        let action = self.workbench_state.custom_actions.iter().find(|action| {
            self.workbench_state
                .workflows
                .iter()
                .find(|flow| flow.id == flow_id)
                .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
                .is_some_and(|step| step.action_id == action.id)
        });
        if let Some(action) = action {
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
                return;
            }
        }
        let action_version = self
            .workbench_state
            .custom_actions
            .iter()
            .find(|action| action.id == current_step.action_id)
            .map(|action| action.version.clone())
            .unwrap_or_default();
        if let Some(step) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter_mut().find(|step| step.id == step_id))
        {
            step.parameters = parameters;
            step.action_version = action_version;
            self.workbench_persist(cx);
            self.workbench_preview.clear();
            cx.notify();
        }
    }

    fn workbench_pick_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window);
        cx.spawn_in(window, async move |this, cx| {
            let picked = dialog.pick_folder().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.folder_dialog_open = false;
                if let Some(folder) = picked {
                    let value = folder.path().to_string_lossy().to_string();
                    let selected = this.workbench_selected.as_deref().and_then(|flow_id| {
                        this.workbench_selected_step.as_deref().and_then(|step_id| {
                            this.workbench_state
                                .workflows
                                .iter()
                                .find(|flow| flow.id == flow_id)
                                .and_then(|flow| flow.steps.iter().find(|step| step.id == step_id))
                        })
                    });
                    let key = selected.and_then(|step| {
                        workflow_action_inputs(step, &this.workbench_state.custom_actions)
                            .into_iter()
                            .find(|input| input.kind == InputKind::Folder)
                            .map(|input| input.id)
                    });
                    if let Some(field) =
                        key.and_then(|key| this.workbench_parameter_inputs.get(&key))
                    {
                        field.update(cx, |input, cx| input.set_value(value, window, cx));
                    } else {
                        this.workbench_parameter_input
                            .update(cx, |input, cx| input.set_value(value, window, cx));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn workbench_make_preview(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == self.workbench_selected.as_deref())
            .cloned()
        else {
            self.show_toast("先选择一个流程", false, cx);
            return;
        };
        let files = if self.workbench_selected_assets.is_empty() {
            self.workbench_state.assets.clone()
        } else {
            self.workbench_state
                .assets
                .iter()
                .filter(|path| self.workbench_selected_assets.contains(*path))
                .cloned()
                .collect()
        };
        let actions = self.workbench_action_library_items();
        let task = self.runtime.spawn_blocking(move || {
            preview_workflow(&files, &flow, &actions, &serde_json::Map::new())
        });
        cx.spawn(async move |this, cx| {
            let rows = task.await.unwrap_or_else(|error| {
                vec![PreviewRow::failure(PathBuf::new(), error.to_string())]
            });
            let _ = this.update(cx, |this, cx| {
                let errors = rows.iter().filter(|row| row.error.is_some()).count();
                this.workbench_preview = rows;
                this.show_toast(
                    &format!(
                        "预览完成：{} 项，{} 项需要处理",
                        this.workbench_preview.len(),
                        errors
                    ),
                    errors > 0,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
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
        let files = if flow.requires_files {
            self.workbench_execution_files()
        } else {
            Vec::new()
        };
        let needs_objects = flow.steps.iter().filter(|step| step.enabled).any(|step| {
            self.workbench_state
                .custom_actions
                .iter()
                .chain(
                    builtin_action_ids()
                        .into_iter()
                        .filter_map(builtin_action_definition)
                        .collect::<Vec<_>>()
                        .iter(),
                )
                .find(|action| action.id == step.action_id)
                .is_none_or(|action| action.target == ActionTarget::AudioFile)
        });
        if files.is_empty() && needs_objects {
            self.show_toast("这个流程的步骤作用于文件：请先在工作文件里选择", false, cx);
            return;
        }
        let running_actions: HashSet<String> = flow
            .steps
            .iter()
            .filter(|step| step.enabled)
            .map(|step| step.action_id.clone())
            .collect();
        let running_objects: HashSet<String> = files.iter().map(|path| path_key(path)).collect();
        if has_workflow_overlap(
            &running_actions,
            &running_objects,
            &self.workbench_running_actions,
        ) {
            self.show_toast("另一个流程正在处理相同文件，等它结束后再运行", true, cx);
            return;
        }
        let mut fields = HashMap::new();
        for input in &flow.runtime_inputs {
            let value = input
                .default_value
                .clone()
                .unwrap_or_else(|| match input.kind {
                    InputKind::Boolean => "false".into(),
                    InputKind::Number => "0".into(),
                    InputKind::Choice => input.choices.first().cloned().unwrap_or_default(),
                    _ => String::new(),
                });
            let placeholder = input
                .placeholder
                .clone()
                .unwrap_or_else(|| input.label.clone());
            let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            entity.update(cx, |state, cx| state.set_value(value, window, cx));
            fields.insert(input.id.clone(), entity);
        }
        self.workbench_run_dialog = Some(RunDialog {
            flow,
            files,
            inputs: serde_json::Map::new(),
            fields,
            preview: None,
            busy: false,
            error: None,
        });
        if self
            .workbench_run_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.flow.runtime_inputs.is_empty())
        {
            self.workbench_preview_run(cx);
        }
        cx.notify();
    }

    fn workbench_run_input_values(
        &self,
        cx: &App,
    ) -> Result<serde_json::Map<String, serde_json::Value>> {
        let Some(dialog) = self.workbench_run_dialog.as_ref() else {
            bail!("运行对话框已关闭");
        };
        let mut values = serde_json::Map::new();
        for input in &dialog.flow.runtime_inputs {
            let raw = dialog
                .fields
                .get(&input.id)
                .map(|field| field.read(cx).value().to_string())
                .unwrap_or_default();
            let value = match input.kind {
                InputKind::Number => {
                    let number = raw
                        .trim()
                        .parse::<f64>()
                        .with_context(|| format!("{} 应为数字", input.label))?;
                    serde_json::json!(number)
                }
                InputKind::Boolean => serde_json::Value::Bool(raw.trim() == "true"),
                InputKind::MultiChoice => serde_json::Value::Array(
                    raw.split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(|value| serde_json::Value::String(value.to_string()))
                        .collect(),
                ),
                InputKind::Choice => {
                    if !input.choices.iter().any(|choice| choice == &raw) {
                        bail!("{} 只能从声明的选项中选择", input.label);
                    }
                    serde_json::Value::String(raw)
                }
                _ => serde_json::Value::String(raw),
            };
            values.insert(input.id.clone(), value);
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
                if let Some(dialog) = self.workbench_run_dialog.as_mut() {
                    dialog.error = Some(format!("{error:#}"));
                }
                cx.notify();
                return;
            }
        };
        let Some(dialog) = self.workbench_run_dialog.as_mut() else {
            return;
        };
        dialog.inputs = inputs.clone();
        dialog.busy = true;
        dialog.error = None;
        let flow = dialog.flow.clone();
        let files = dialog.files.clone();
        let actions = self.workbench_action_library_items();
        let task = self
            .runtime
            .spawn_blocking(move || preview_workflow(&files, &flow, &actions, &inputs));
        cx.spawn(async move |this, cx| {
            let rows = task.await.unwrap_or_else(|error| {
                vec![PreviewRow::failure(PathBuf::new(), error.to_string())]
            });
            let _ = this.update(cx, |this, cx| {
                if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                    dialog.busy = false;
                    dialog.preview = Some(rows);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn workbench_execute_from_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.workbench_run_dialog.take() else {
            return;
        };
        let has_errors = dialog
            .preview
            .as_ref()
            .is_some_and(|rows| rows.iter().any(|row| row.error.is_some()));
        if dialog.preview.is_none() || has_errors {
            self.workbench_run_dialog = Some(dialog);
            self.show_toast("预览存在错误，先修正再执行", true, cx);
            return;
        }
        self.workbench_launch(dialog.flow, dialog.files, dialog.inputs, cx);
        cx.notify();
    }
    fn workbench_execution_files(&self) -> Vec<PathBuf> {
        if self.workbench_selected_assets.is_empty() {
            self.workbench_state.assets.clone()
        } else {
            self.workbench_state
                .assets
                .iter()
                .filter(|path| self.workbench_selected_assets.contains(*path))
                .cloned()
                .collect()
        }
    }

    fn workbench_confirm_parallel_run(&mut self, cx: &mut Context<Self>) {
        if let Some((flow, files)) = self.workbench_pending_run.take() {
            self.workbench_launch(flow, files, serde_json::Map::new(), cx);
        }
    }

    fn workbench_launch(
        &mut self,
        flow: Workflow,
        files: Vec<PathBuf>,
        inputs: serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let run_id = new_id();
        let actions = flow
            .steps
            .iter()
            .filter(|step| step.enabled)
            .map(|step| step.action_id.clone())
            .collect();
        let objects = files.iter().map(|path| path_key(path)).collect();
        self.workbench_running_actions
            .insert(run_id.clone(), (actions, objects));
        self.workbench_busy = true;
        self.workbench_preview.clear();
        cx.notify();
        let actions = self.workbench_action_library_items();
        let task = self
            .runtime
            .spawn_blocking(move || execute_workflow(&files, &flow, &actions, &inputs));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.workbench_running_actions.remove(&run_id);
                this.workbench_busy = !this.workbench_running_actions.is_empty();
                match result {
                    Ok(Ok(report)) => {
                        this.workbench_preview = report.rows;
                        let text = format!(
                            "工作流完成：成功 {}，失败 {}",
                            report.succeeded, report.failed
                        );
                        this.show_toast(&text, report.failed > 0, cx);
                    }
                    Ok(Err(error)) => this.show_toast(&format!("工作流未执行：{error}"), true, cx),
                    Err(error) => this.show_toast(&format!("工作流任务失败：{error}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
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
        let bundle =
            match WorkflowBundle::from_workflow(&flow, &self.workbench_state.custom_actions) {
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
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window).add_filter("MusicDesk 流程", &["json"]);
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let picked = dialog.pick_file().await;
            let imported = if let Some(file) = picked {
                let path = file.path().to_owned();
                runtime
                    .spawn_blocking(move || {
                        let bytes = std::fs::read(path)?;
                        if bytes.len() > 16 * 1024 * 1024 {
                            anyhow::bail!("流程包超过16 MiB");
                        }
                        WorkflowBundle::decode(&bytes)
                    })
                    .await
                    .ok()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(result) = imported {
                    match result {
                        Ok(bundle) => {
                            if let Err(error) = validate_bundle_actions(
                                &bundle,
                                &this.workbench_state.custom_actions,
                            ) {
                                this.show_toast(&error.to_string(), true, cx);
                            } else {
                                this.workbench_pending_flow_import = Some(bundle);
                            }
                        }
                        Err(error) => this.show_toast(&format!("流程导入失败：{error}"), true, cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// State of the pre-run dialog: collect run-time inputs, show the complete
/// preview, then execute. Execution re-plans and re-checks conflicts.
pub struct RunDialog {
    pub flow: Workflow,
    pub files: Vec<PathBuf>,
    pub inputs: serde_json::Map<String, serde_json::Value>,
    pub fields: HashMap<String, Entity<InputState>>,
    pub preview: Option<Vec<PreviewRow>>,
    pub busy: bool,
    pub error: Option<String>,
}
#[derive(Clone, Debug)]
pub struct PreviewRow {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub error: Option<String>,
}

impl PreviewRow {
    fn failure(source: PathBuf, error: String) -> Self {
        Self {
            source,
            target: None,
            error: Some(error),
        }
    }
}

#[derive(Clone)]
struct PlannedOperation {
    target: PathBuf,
    move_source: bool,
}

#[derive(Clone)]
struct PlannedFile {
    source: PathBuf,
    operations: Vec<PlannedOperation>,
    target: PathBuf,
}

struct ExecutionReport {
    rows: Vec<PreviewRow>,
    succeeded: usize,
    failed: usize,
}

fn workbench_add_action_controls(
    id: &'static str,
    selected_index: Option<usize>,
    custom_action_names: &[String],
    compact: bool,
) -> Vec<AnyElement> {
    let placements = match selected_index {
        Some(index) => vec![
            (
                if compact {
                    "前插入"
                } else {
                    "选中项前添加"
                },
                Some(index),
            ),
            (
                if compact {
                    "后插入"
                } else {
                    "选中项后添加"
                },
                Some(index + 1),
            ),
        ],
        None => vec![("添加到末尾", None)],
    };
    placements
        .into_iter()
        .enumerate()
        .map(|(placement_index, (button_label, insert_at))| {
            let names = custom_action_names.to_vec();
            Button::new((id, placement_index))
                .icon(gpui_component::Icon::default().path("icons/plus.svg"))
                .label(button_label)
                .popup_menu(move |mut menu, _, _| {
                    for (index, name) in ["重命名文件", "复制文件", "移动文件"]
                        .into_iter()
                        .enumerate()
                    {
                        menu = menu.menu_with_check(
                            name,
                            false,
                            Box::new(WorkbenchAddAction { index, insert_at }),
                        );
                    }
                    for (index, name) in names.iter().enumerate() {
                        menu = menu.menu_with_check(
                            name.clone(),
                            false,
                            Box::new(WorkbenchAddAction {
                                index: index + 3,
                                insert_at,
                            }),
                        );
                    }
                    menu
                })
                .into_any_element()
        })
        .collect()
}

/// Numbered block header used by the action designer.
fn action_design_block(number: &str, title: &str, hint: &str) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.))
        .pt(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(18.))
                        .rounded(px(5.))
                        .bg(ui::tokens::accent_soft())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(number.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(ui::tokens::text_tertiary())
                .child(hint.to_string()),
        )
}

fn action_label(id: &str, actions: &[CustomAction]) -> String {
    if let Some(action) = actions.iter().find(|action| action.id == id) {
        return action.name.clone();
    }
    match id {
        "musicdesk.rename_file" => "重命名文件".into(),
        "musicdesk.move_file" => "移动到目录".into(),
        "musicdesk.copy_file" => "复制到目录".into(),
        _ => actions
            .iter()
            .find(|action| action.id == id)
            .map(|action| action.name.clone())
            .unwrap_or_else(|| "未支持的动作".into()),
    }
}

fn nonempty_input(value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.trim().to_string())
}

fn action_input_default(input: &ActionInput) -> Option<serde_json::Value> {
    let Some(value) = input.default_value.as_ref() else {
        return match input.kind {
            InputKind::Boolean => Some(serde_json::Value::Bool(false)),
            InputKind::Choice => input
                .choices
                .first()
                .cloned()
                .map(serde_json::Value::String),
            _ => None,
        };
    };
    match input.kind {
        InputKind::Text | InputKind::File | InputKind::Folder => {
            Some(serde_json::Value::String(value.clone()))
        }
        InputKind::Number => value
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(|value| serde_json::json!(value)),
        InputKind::Boolean => value.parse::<bool>().ok().map(serde_json::Value::Bool),
        InputKind::Choice => input
            .choices
            .contains(value)
            .then(|| serde_json::Value::String(value.clone())),
        InputKind::MultiChoice => Some(serde_json::Value::Array(
            value
                .split('|')
                .map(str::trim)
                .filter(|value| {
                    !value.is_empty() && input.choices.iter().any(|choice| choice == value)
                })
                .map(|value| serde_json::Value::String(value.to_string()))
                .collect(),
        )),
    }
}

fn action_input_value_valid(input: &ActionInput, value: &serde_json::Value) -> bool {
    match input.kind {
        InputKind::Text | InputKind::File | InputKind::Folder => value.is_string(),
        InputKind::Number => value.as_f64().is_some_and(f64::is_finite),
        InputKind::Boolean => value.is_boolean(),
        InputKind::Choice => value
            .as_str()
            .is_some_and(|value| input.choices.iter().any(|choice| choice == value)),
        InputKind::MultiChoice => value.as_array().is_some_and(|values| {
            values.iter().all(|value| {
                value
                    .as_str()
                    .is_some_and(|value| input.choices.iter().any(|choice| choice == value))
            })
        }),
    }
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
    if let Some(action) = actions.iter().find(|action| action.id == step.action_id) {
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
    match step.action_id.as_str() {
        "musicdesk.rename_file" => {
            "模板字段：{title} {artist} {album} {album_artist} {genre} {year} {track} {ext} {format} {filename} {size_bucket} {duration_bucket}".into()
        }
        "musicdesk.move_file" | "musicdesk.copy_file" => {
            "目标模板：{album_artist}/{album}/{title}；分类字段含 {format}、{size_bucket}、{duration_bucket}，缺失标签显示“未知”".into()
        }
        _ => "动作定义未安装；当前不可执行".into(),
    }
}

fn workflow_action_inputs(step: &WorkflowStep, actions: &[CustomAction]) -> Vec<ActionInput> {
    if let Some(action) = actions.iter().find(|action| action.id == step.action_id) {
        return action.inputs.clone();
    }
    let (id, label, kind, default_value) = match step.action_id.as_str() {
        "musicdesk.rename_file" => (
            "pattern",
            "文件名模板",
            InputKind::Text,
            Some("{title}-{artist}.{ext}"),
        ),
        "musicdesk.move_file" => ("destination", "目标目录模板", InputKind::Folder, Some("")),
        "musicdesk.copy_file" => ("destination", "目标目录模板", InputKind::Folder, Some("")),
        _ => return Vec::new(),
    };
    vec![ActionInput {
        id: id.into(),
        label: label.into(),
        kind,
        required: true,
        default_value: default_value.map(str::to_string),
        placeholder: None,
        choices: Vec::new(),
    }]
}

fn value_to_input_text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| value.to_string())
}

fn input_kind_label(kind: InputKind) -> &'static str {
    match kind {
        InputKind::Text => "文字",
        InputKind::Number => "数字",
        InputKind::Boolean => "布尔值",
        InputKind::File => "文件",
        InputKind::Folder => "目录",
        InputKind::Choice => "枚举",
        InputKind::MultiChoice => "多选",
    }
}

fn preview_workflow(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Vec<PreviewRow> {
    let mut rows = Vec::new();
    let mut plans = Vec::new();
    let mut plan_errors = HashMap::new();
    let steps = flow
        .steps
        .iter()
        .filter(|step| step.enabled)
        .collect::<Vec<_>>();
    if steps.is_empty() {
        return vec![PreviewRow::failure(
            PathBuf::new(),
            "流程没有启用的步骤".into(),
        )];
    }
    for source in files
        .iter()
        .filter(|path| crate::domain::supported_audio_path(path))
    {
        let mut current = source.clone();
        let (metadata, duration_seconds, size_bytes) = track_context(source);
        let mut operations = Vec::new();
        let mut error = None;
        for step in &steps {
            let Some(action) = actions.iter().find(|action| action.id == step.action_id) else {
                error = Some(format!("动作未注册：{}", step.action_id));
                break;
            };
            let result = match &action.implementation {
                ActionImplementation::Script { source } => run_script_instruction(
                    source,
                    action,
                    step,
                    flow_inputs,
                    &current,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                ),
                _ => match resolve_step(step, action, flow_inputs) {
                    Ok(resolved) => crate::workbench_actions::run(
                        &crate::workbench_actions::StepContext {
                            current: &current,
                            step: &resolved,
                            metadata: &metadata,
                            duration_seconds,
                            size_bytes,
                        },
                        &action.implementation,
                    )
                    .map(|outcome| (outcome.target, outcome.move_source)),
                    Err(reason) => Err(reason),
                },
            };
            match result {
                Ok((target, move_source)) => {
                    if target != current {
                        operations.push(PlannedOperation {
                            target: target.clone(),
                            move_source,
                        });
                        current = target;
                    }
                }
                Err(reason) => {
                    error = Some(format!("{reason:#}"));
                    break;
                }
            }
        }
        if let Some(error) = error {
            plan_errors.insert(source.clone(), error);
        } else {
            plans.push(PlannedFile {
                source: source.clone(),
                operations,
                target: current,
            });
        }
    }
    let mut targets = HashMap::<String, PathBuf>::new();
    for plan in &plans {
        for operation in &plan.operations {
            let key = path_key(&operation.target);
            if let Some(previous_source) = targets.insert(key, plan.source.clone()) {
                plan_errors.insert(
                    previous_source,
                    format!("批次中有多个文件目标相同：{}", operation.target.display()),
                );
                plan_errors.insert(
                    plan.source.clone(),
                    format!("批次中有多个文件目标相同：{}", operation.target.display()),
                );
            }
            if operation.target.exists() && operation.target != plan.source {
                plan_errors.insert(
                    plan.source.clone(),
                    format!("目标文件已存在：{}", operation.target.display()),
                );
            }
        }
    }
    for path in files
        .iter()
        .filter(|path| crate::domain::supported_audio_path(path))
    {
        if let Some(error) = plan_errors.remove(path) {
            rows.push(PreviewRow::failure(path.clone(), error));
        } else if let Some(plan) = plans.iter().find(|plan| &plan.source == path) {
            rows.push(PreviewRow {
                source: path.clone(),
                target: Some(plan.target.clone()),
                error: None,
            });
        }
    }
    rows
}

fn build_plan(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<PlannedFile>> {
    let rows = preview_workflow(files, flow, actions, flow_inputs);
    if let Some(row) = rows.iter().find(|row| row.error.is_some()) {
        bail!(
            "{}：{}",
            row.source.display(),
            row.error.as_deref().unwrap_or("预览失败")
        );
    }
    let steps = flow
        .steps
        .iter()
        .filter(|step| step.enabled)
        .collect::<Vec<_>>();
    let mut plans = Vec::new();
    for source in files
        .iter()
        .filter(|path| crate::domain::supported_audio_path(path))
    {
        let mut current = source.clone();
        let (metadata, duration_seconds, size_bytes) = track_context(source);
        let mut operations = Vec::new();
        for step in &steps {
            let action = actions
                .iter()
                .find(|action| action.id == step.action_id)
                .with_context(|| format!("动作未注册：{}", step.action_id))?;
            let (target, move_source) = match &action.implementation {
                ActionImplementation::Script { source } => run_script_instruction(
                    source,
                    action,
                    step,
                    flow_inputs,
                    &current,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                )?,
                _ => {
                    let resolved = resolve_step(step, action, flow_inputs)?;
                    let outcome = crate::workbench_actions::run(
                        &crate::workbench_actions::StepContext {
                            current: &current,
                            step: &resolved,
                            metadata: &metadata,
                            duration_seconds,
                            size_bytes,
                        },
                        &action.implementation,
                    )?;
                    (outcome.target, outcome.move_source)
                }
            };
            if target != current {
                operations.push(PlannedOperation {
                    target: target.clone(),
                    move_source,
                });
                current = target;
            }
        }
        plans.push(PlannedFile {
            source: source.clone(),
            operations,
            target: current,
        });
    }
    Ok(plans)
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

fn has_workflow_overlap(
    actions: &HashSet<String>,
    objects: &HashSet<String>,
    running: &HashMap<String, (HashSet<String>, HashSet<String>)>,
) -> bool {
    running.values().any(|(running_actions, running_objects)| {
        !actions.is_disjoint(running_actions) && !objects.is_disjoint(running_objects)
    })
}

fn execute_workflow(
    files: &[PathBuf],
    flow: &Workflow,
    actions: &[CustomAction],
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
) -> Result<ExecutionReport> {
    let plans = build_plan(files, flow, actions, flow_inputs)?;
    let parallelism = flow.parallelism.clamp(1, 32).min(plans.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let output = std::sync::Mutex::new(Vec::<PreviewRow>::with_capacity(plans.len()));
    std::thread::scope(|scope| {
        for _ in 0..parallelism {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(plan) = plans.get(index) else { break };
                    let result = execute_file(plan);
                    let row = match result {
                        Ok(()) => PreviewRow {
                            source: plan.source.clone(),
                            target: Some(plan.target.clone()),
                            error: None,
                        },
                        Err(error) => PreviewRow::failure(plan.source.clone(), error.to_string()),
                    };
                    output.lock().unwrap_or_else(|e| e.into_inner()).push(row);
                }
            });
        }
    });
    let mut rows = output.into_inner().unwrap_or_default();
    rows.sort_by_key(|a| path_key(&a.source));
    let failed = rows.iter().filter(|row| row.error.is_some()).count();
    let succeeded = rows.len() - failed;
    let report = ExecutionReport {
        rows,
        succeeded,
        failed,
    };
    let log = crate::settings::settings_path().with_file_name("workbench-runs.jsonl");
    let _ = append_run_log(&log, flow, &report);
    Ok(report)
}

/// Appends one JSON line per run so batch history survives restarts.
fn append_run_log(path: &Path, flow: &Workflow, report: &ExecutionReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let errors: Vec<&str> = report
        .rows
        .iter()
        .filter_map(|row| row.error.as_deref())
        .take(5)
        .collect();
    let line = serde_json::json!({
        "at": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or_default(),
        "flow_id": flow.id,
        "flow_name": flow.name,
        "files": report.rows.len(),
        "succeeded": report.succeeded,
        "failed": report.failed,
        "errors": errors,
    });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    use std::io::Write;
    writeln!(file, "{line}")?;
    Ok(())
}

fn execute_file(plan: &PlannedFile) -> Result<()> {
    let mut current = plan.source.clone();
    for operation in &plan.operations {
        if !current.is_file() {
            bail!("源文件已不存在：{}", current.display());
        }
        if let Some(parent) = operation.target.parent() {
            fs::create_dir_all(parent)?;
        }
        copy_create_new(&current, &operation.target)?;
        if operation.move_source
            && let Err(error) = fs::remove_file(&current)
        {
            let _ = fs::remove_file(&operation.target);
            return Err(error.into());
        }
        current = operation.target.clone();
    }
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
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && is_workspace_file(&path) {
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
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub parallelism: usize,
    pub enabled: bool,
    pub steps: Vec<WorkflowStep>,
    /// File-object flows run on the selected files; a flow that only uses
    /// run-time inputs can turn this off and run with one click.
    #[serde(default = "default_true")]
    pub requires_files: bool,
    /// Values asked for before the run (rendered as a form; `{input:<id>}` in
    /// action templates reads them).
    #[serde(default)]
    pub runtime_inputs: Vec<ActionInput>,
}

fn default_true() -> bool {
    true
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "新建流程".into(),
            parallelism: 2,
            enabled: false,
            steps: Vec::new(),
            requires_files: true,
            runtime_inputs: Vec::new(),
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
        target: ActionTarget::AudioFile,
        license: "MIT".into(),
        category: ActionCategory::ObjectAction,
        inputs: Vec::new(),
        outputs: Vec::new(),
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::SerializeByResource,
        idempotent: false,
        error_policy: ErrorPolicy::Stop,
        permissions: Vec::new(),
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
    Script,
}

impl ImplementationKind {
    pub(crate) const ALL: [Self; 4] = [Self::Rename, Self::Move, Self::Copy, Self::Script];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Rename => "重命名文件",
            Self::Move => "移动到目录",
            Self::Copy => "复制到目录",
            Self::Script => "脚本动作",
        }
    }

    pub(crate) fn template_label(self) -> &'static str {
        match self {
            Self::Rename => "文件名模板",
            Self::Move | Self::Copy => "目标目录模板",
            Self::Script => "执行脚本",
        }
    }

    pub(crate) fn from_implementation(implementation: &ActionImplementation) -> (Self, String) {
        match implementation {
            ActionImplementation::Rename { pattern } => (Self::Rename, pattern.clone()),
            ActionImplementation::Move { destination } => (Self::Move, destination.clone()),
            ActionImplementation::Copy { destination } => (Self::Copy, destination.clone()),
            ActionImplementation::Script { source } => (Self::Script, source.clone()),
            ActionImplementation::Unsupported => (Self::Rename, String::new()),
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
    Workflow,
    MusicLibrary,
    System,
}

impl ActionTarget {
    const ALL: [Self; 4] = [
        Self::AudioFile,
        Self::Workflow,
        Self::MusicLibrary,
        Self::System,
    ];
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
    pub default_value: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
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
    item: serde_json::Value,
    input: serde_json::Value,
}

#[derive(Debug, Serialize, Deserialize)]
struct ActionWorkerResponse {
    value: Option<serde_json::Value>,
    logs: Vec<String>,
    error: Option<String>,
}

pub fn action_worker_main() -> Result<()> {
    use std::io::{Read, Write};
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 2 * 1024 * 1024 {
        bail!("动作请求超过2 MiB");
    }
    let request: ActionWorkerRequest = serde_json::from_slice(&bytes)?;
    let response = match evaluate_action_code(request) {
        Ok((value, logs)) => ActionWorkerResponse {
            value: Some(value),
            logs,
            error: None,
        },
        Err(error) => ActionWorkerResponse {
            value: None,
            logs: Vec::new(),
            error: Some(format!("{error:#}")),
        },
    };
    let response_bytes = serde_json::to_vec(&response)?;
    if response_bytes.len() > ACTION_OUTPUT_LIMIT {
        bail!("动作响应超过256 KiB");
    }
    std::io::stdout().write_all(&response_bytes)?;
    Ok(())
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
        target: ActionTarget::AudioFile,
        license: "MIT".into(),
        category: ActionCategory::ObjectAction,
        inputs: Vec::new(),
        outputs: Vec::new(),
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::ParallelSafe,
        idempotent: true,
        error_policy: ErrorPolicy::Stop,
        permissions: Vec::new(),
        implementation_hash: String::new(),
        code: request.code,
        implementation: ActionImplementation::Unsupported,
    };
    let response = match run_action_sample(&action, request.item, request.input) {
        Ok((value, logs)) => ActionWorkerResponse {
            value: Some(value),
            logs,
            error: None,
        },
        Err(error) => ActionWorkerResponse {
            value: None,
            logs: Vec::new(),
            error: Some(format!("{error:#}")),
        },
    };
    std::io::stdout().write_all(&serde_json::to_vec(&response)?)?;
    Ok(())
}

fn evaluate_action_code(request: ActionWorkerRequest) -> Result<(serde_json::Value, Vec<String>)> {
    use rquickjs::{Context as JsContext, Function, Runtime};
    use std::{cell::RefCell, rc::Rc};

    let runtime = Runtime::new()?;
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let context = JsContext::full(&runtime)?;
    let logs = Rc::new(RefCell::new(Vec::<String>::new()));
    let output_logs = logs.clone();
    context.with(|ctx| -> Result<()> {
        let globals = ctx.globals();
        let log = Function::new(ctx.clone(), move |level: String, message: String| {
            let mut entries = output_logs.borrow_mut();
            if entries.len() < 100 {
                entries.push(format!("{}: {}", level.chars().take(16).collect::<String>(), message.chars().take(2048).collect::<String>()));
            }
        })?;
        globals.set("__actionLog", log)?;
        globals.set("__actionItem", serde_json::to_string(&request.item)?)?;
        globals.set("__actionInput", serde_json::to_string(&request.input)?)?;
        ctx.eval::<(), _>("globalThis.__actionValue = null; globalThis.__actionError = null;")?;
        ctx.eval::<(), _>(request.code.as_str()).context("动作源码初始化失败")?;
        ctx.eval::<(), _>(r#"
            if (typeof run !== "function") throw new Error("动作必须定义 run(ctx, item, input)");
            const __ctx = {
              log: (level, message) => __actionLog(String(level), String(message)),
              checkCancelled: () => false,
              reportProgress: (_value) => {}
            };
            Promise.resolve().then(() => run(__ctx, JSON.parse(__actionItem), JSON.parse(__actionInput)))
              .then(value => { globalThis.__actionValue = JSON.stringify(value === undefined ? null : value); },
                    error => { globalThis.__actionError = String(error); });
        "#)?;
        Ok(())
    })?;
    let mut completed = false;
    for _ in 0..100_000 {
        let ready = context.with(|ctx| -> Result<bool> {
            let globals = ctx.globals();
            let error: Option<String> = globals.get("__actionError")?;
            if let Some(error) = error {
                bail!(
                    "动作执行失败：{}",
                    error.chars().take(2048).collect::<String>()
                );
            }
            Ok(globals.get::<_, Option<String>>("__actionValue")?.is_some())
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
    let value = context.with(|ctx| -> Result<serde_json::Value> {
        let serialized: String = ctx.globals().get("__actionValue")?;
        Ok(serde_json::from_str(&serialized)?)
    })?;
    Ok((value, logs.borrow().clone()))
}

pub fn run_action_sample(
    action: &CustomAction,
    item: serde_json::Value,
    input: serde_json::Value,
) -> Result<(serde_json::Value, Vec<String>)> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    validate_action(action)?;
    validate_action_input(&action.inputs, &input)?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--musicdesk-workbench-action-host")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().context("动作 worker stdout 不可用")?;
    let reader = thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout
            .by_ref()
            .take(ACTION_OUTPUT_LIMIT as u64 + 1)
            .read_to_end(&mut output);
        result.map(|_| output)
    });
    let request = ActionWorkerRequest {
        code: action.code.clone(),
        item,
        input,
    };
    let request_bytes = serde_json::to_vec(&request)?;
    if request_bytes.len() > 2 * 1024 * 1024 {
        bail!("动作样例输入超过2 MiB");
    }
    child
        .stdin
        .take()
        .context("动作 worker stdin 不可用")?
        .write_all(&request_bytes)?;
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(6);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            bail!("动作样例运行超过6秒，worker已终止");
        }
        thread::sleep(Duration::from_millis(20));
    };
    let output = reader
        .join()
        .map_err(|_| anyhow::anyhow!("动作输出读取线程异常"))??;
    if output.len() > ACTION_OUTPUT_LIMIT {
        bail!("动作输出超过256 KiB");
    }
    if !status.success() {
        bail!("动作 worker 异常退出");
    }
    let response: ActionWorkerResponse = serde_json::from_slice(&output)?;
    if let Some(error) = response.error {
        bail!("{error}");
    }
    let value = response.value.unwrap_or(serde_json::Value::Null);
    validate_action_output(&action.outputs, &value)?;
    Ok((value, response.logs))
}

fn validate_action_output(outputs: &[ActionOutput], value: &serde_json::Value) -> Result<()> {
    if outputs.is_empty() {
        return Ok(());
    }
    let object = value.as_object().context("动作必须返回 JSON 对象")?;
    for output in outputs {
        let value = object
            .get(&output.id)
            .with_context(|| format!("动作结果缺少输出：{}", output.id))?;
        let valid = match output.kind {
            InputKind::Text | InputKind::File | InputKind::Folder | InputKind::Choice => {
                value.is_string()
            }
            InputKind::Number => value.is_number(),
            InputKind::Boolean => value.is_boolean(),
            InputKind::MultiChoice => value.is_array(),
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

pub fn encode_action_package(action: &CustomAction) -> Result<Vec<u8>> {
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
    if is_builtin_action_id(&action.id) {
        bail!("内置动作 ID 不能通过动作包替换");
    }
    validate_action(&action)?;
    if action.license.trim().is_empty() {
        bail!("动作包必须声明许可证");
    }
    Ok(action)
}

impl WorkflowBundle {
    pub fn from_workflow(workflow: &Workflow, actions: &[CustomAction]) -> Result<Self> {
        let referenced = workflow
            .steps
            .iter()
            .map(|step| step.action_id.as_str())
            .collect::<HashSet<_>>();
        let custom_actions = actions
            .iter()
            .filter(|action| {
                referenced.contains(action.id.as_str()) && !is_builtin_action_id(&action.id)
            })
            .cloned()
            .collect();
        let bundle = Self {
            format_version: WORKFLOW_FORMAT_VERSION,
            workflows: vec![workflow.clone()],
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
        for action in &self.custom_actions {
            validate_action(action)?;
            if !action_ids.insert(action.id.as_str()) {
                bail!("重复的动作 ID：{}", action.id);
            }
        }
        let mut workflow_ids = HashSet::new();
        for workflow in &self.workflows {
            validate_workflow(workflow, &action_ids)?;
            for step in &workflow.steps {
                if let Some(action) = self
                    .custom_actions
                    .iter()
                    .find(|action| action.id == step.action_id)
                {
                    if !step.action_version.is_empty() && step.action_version != action.version {
                        bail!(
                            "步骤 {} 锁定的动作版本 {} 不匹配包内版本 {}",
                            step.id,
                            step.action_version,
                            action.version
                        );
                    }
                    validate_step_parameters(step, action)?;
                }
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
    validate_action_input(
        &action.inputs,
        &serde_json::Value::Object(step.parameters.clone()),
    )
    .with_context(|| format!("步骤 {} 的参数无效", step.id))
}

fn validate_action_input(inputs: &[ActionInput], values: &serde_json::Value) -> Result<()> {
    let parameters = values.as_object().context("参数必须是 JSON 对象")?;
    for input in inputs {
        let value = parameters.get(&input.id);
        if input.required && value.is_none() {
            bail!("缺少必填参数：{}", input.label);
        }
        let Some(value) = value else { continue };
        if input.required && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            bail!("必填参数不能为空：{}", input.label);
        }
        if input.required && value.as_array().is_some_and(|values| values.is_empty()) {
            bail!("必填参数不能为空：{}", input.label);
        }
        let valid = match input.kind {
            InputKind::Text | InputKind::File | InputKind::Folder => value.is_string(),
            InputKind::Number => value.is_number(),
            InputKind::Boolean => value.is_boolean(),
            InputKind::Choice => value
                .as_str()
                .is_some_and(|value| input.choices.contains(&value.to_string())),
            InputKind::MultiChoice => value.as_array().is_some_and(|values| {
                values.iter().all(|value| {
                    value
                        .as_str()
                        .is_some_and(|value| input.choices.contains(&value.to_string()))
                })
            }),
        };
        if !valid {
            bail!("参数类型或选项无效：{}", input.label);
        }
    }
    for key in parameters.keys() {
        if !inputs.iter().any(|input| input.id == *key) {
            bail!("包含动作未声明的参数：{}", key);
        }
    }
    Ok(())
}

pub fn validate_workflow(workflow: &Workflow, action_ids: &HashSet<&str>) -> Result<()> {
    validate_id(&workflow.id, "流程")?;
    if workflow.name.trim().is_empty() {
        bail!("流程名称不能为空");
    }
    if !(1..=32).contains(&workflow.parallelism) {
        bail!("流程并行度必须在 1 到 32 之间");
    }
    let mut runtime_ids = HashSet::new();
    for input in &workflow.runtime_inputs {
        if input.id.trim().is_empty() || !runtime_ids.insert(input.id.as_str()) {
            bail!("运行期输入 ID 为空或重复：{}", input.id);
        }
        if input.label.trim().is_empty() {
            bail!("运行期输入缺少显示名：{}", input.id);
        }
        if input.kind == InputKind::Choice && input.choices.is_empty() {
            bail!("运行期输入 {} 是选项类型但没有选项", input.label);
        }
    }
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
    }
    Ok(())
}

fn validate_bundle_actions(bundle: &WorkflowBundle, installed: &[CustomAction]) -> Result<()> {
    let mut ids = HashSet::new();
    for action in &bundle.custom_actions {
        if !ids.insert(action.id.as_str()) {
            bail!("流程包包含重复动作 ID，未导入任何内容");
        }
        if installed
            .iter()
            .find(|existing| existing.id == action.id)
            .is_some_and(|existing| existing != action)
        {
            bail!("流程包含有内容不同的同 ID 动作，请先在动作管理中处理冲突");
        }
    }
    Ok(())
}

fn validate_action(action: &CustomAction) -> Result<()> {
    validate_id(&action.id, "动作")?;
    if action.name.trim().is_empty() || action.version.trim().is_empty() {
        bail!("自定义动作需要名称和版本");
    }
    if action.code.len() > ACTION_SOURCE_LIMIT {
        bail!("自定义动作源码超过1 MiB：{}", action.name);
    }
    if action.inputs.len() > 64 {
        bail!("单个动作最多定义64个参数：{}", action.name);
    }
    if !action.implementation_hash.is_empty() {
        let expected = implementation_digest(&action.code, &action.implementation);
        if !expected.eq_ignore_ascii_case(&action.implementation_hash) {
            bail!("动作实现哈希与定义不匹配：{}", action.name);
        }
    }
    let mut input_ids = HashSet::new();
    for input in &action.inputs {
        validate_id(&input.id, "参数")?;
        if input.label.trim().is_empty() || !input_ids.insert(input.id.as_str()) {
            bail!("动作参数名称不能为空且 ID 不能重复：{}", action.name);
        }
        if input.kind == InputKind::Choice {
            let choices: HashSet<_> = input.choices.iter().map(String::as_str).collect();
            if input.choices.is_empty()
                || input.choices.len() > 64
                || input
                    .choices
                    .iter()
                    .any(|value| value.trim().is_empty() || value.len() > 256)
                || choices.len() != input.choices.len()
            {
                bail!("枚举参数必须声明不重复的非空选项：{}", input.label);
            }
        } else if !input.choices.is_empty() {
            bail!("只有枚举参数可以声明选项：{}", input.label);
        }
        if input
            .placeholder
            .as_ref()
            .is_some_and(|value| value.len() > 512)
        {
            bail!("文本输入提示不能超过512字节：{}", input.label);
        }
        if let Some(default) = &input.default_value {
            if action_input_default(input).is_none() {
                bail!("参数默认值类型无效或不在选项中：{}", input.label);
            }
            if input.required && default.trim().is_empty() {
                bail!("必填参数的默认值不能为空：{}", input.label);
            }
        }
    }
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
        "musicdesk.match_tags",
        "musicdesk.rename_file",
        "musicdesk.move_file",
        "musicdesk.copy_file",
        "musicdesk.run_program",
        "musicdesk.shutdown",
    ]
}

fn is_builtin_action_id(id: &str) -> bool {
    builtin_action_ids().contains(&id)
}

/// What the store actually does with this action, derived from its declaration
/// rather than from its id or a sample run.
fn action_execution_status(action: &CustomAction) -> &'static str {
    match action.implementation {
        ActionImplementation::Rename { .. } => "可执行 · 重命名",
        ActionImplementation::Move { .. } => "可执行 · 移动",
        ActionImplementation::Copy { .. } => "可执行 · 复制",
        ActionImplementation::Script { .. } => "可执行 · 脚本",
        ActionImplementation::Unsupported => "未接入执行器",
    }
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
fn run_script_instruction(
    source_text: &str,
    action: &CustomAction,
    step: &WorkflowStep,
    flow_inputs: &serde_json::Map<String, serde_json::Value>,
    current: &Path,
    metadata: &crate::library::TrackMetadata,
    duration_seconds: u64,
    size_bytes: u64,
) -> Result<(PathBuf, bool)> {
    validate_step_parameters(step, action)?;
    let mut scripted = action.clone();
    scripted.code = source_text.to_string();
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
        &scripted,
        item,
        serde_json::Value::Object(step.parameters.clone()),
    )?;
    script_instruction_target(current, &value)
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
        ActionImplementation::Unsupported => {
            bail!("动作「{}」未接入执行器（{}）", action.name, action.id)
        }
        ActionImplementation::Script { .. } => {
            // The script host resolves these; the pure executor cannot.
            return Ok(resolved);
        }
        ActionImplementation::Rename { pattern } => {
            resolved.parameters.insert(
                "pattern".into(),
                serde_json::Value::String(substitute_references_deep(
                    pattern,
                    &step.parameters,
                    flow_inputs,
                )?),
            );
        }
        ActionImplementation::Move { destination } | ActionImplementation::Copy { destination } => {
            resolved.parameters.insert(
                "destination".into(),
                serde_json::Value::String(substitute_references_deep(
                    destination,
                    &step.parameters,
                    flow_inputs,
                )?),
            );
        }
    }
    Ok(resolved)
}

fn builtin_action_definition(id: &str) -> Option<CustomAction> {
    let (name, description, target, inputs, permissions) = match id {
        "musicdesk.match_tags" => (
            "匹配标签",
            "从本地或在线候选中补全音频标签。",
            ActionTarget::AudioFile,
            Vec::new(),
            vec![
                ActionPermission::MetadataRead,
                ActionPermission::MetadataWrite,
            ],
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
                default_value: Some("{title}-{artist}.{ext}".into()),
                placeholder: Some("例如 {artist}/{title}.{ext}".into()),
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
                default_value: None,
                placeholder: Some("例如 {album_artist}/{album}".into()),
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
            "内置动作定义；当前工作流执行器尚未接入该动作。",
            ActionTarget::System,
            vec![ActionInput {
                id: "program".into(),
                label: "程序路径".into(),
                kind: InputKind::File,
                required: true,
                default_value: None,
                placeholder: Some("选择要运行的程序".into()),
                choices: Vec::new(),
            }],
            vec![ActionPermission::ExternalProgram],
        ),
        "musicdesk.shutdown" => (
            "关机",
            "内置动作定义；当前工作流执行器尚未接入该动作。",
            ActionTarget::System,
            Vec::new(),
            vec![ActionPermission::SystemControl],
        ),
        _ => return None,
    };
    let code = "export async function run(ctx, item, input) {\n  return {};\n}".to_string();
    let implementation = match id {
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
    Some(CustomAction {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        description: description.into(),
        target,
        license: "MIT".into(),
        category: if matches!(target, ActionTarget::System) {
            ActionCategory::GlobalAction
        } else {
            ActionCategory::ObjectAction
        },
        inputs,
        outputs: Vec::new(),
        resource_scope: ResourceScope::PerFile,
        concurrency_policy: ConcurrencyPolicy::SerializeByResource,
        idempotent: false,
        error_policy: ErrorPolicy::Stop,
        permissions,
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

pub fn load_state() -> WorkbenchState {
    let mut state: WorkbenchState = fs::read(state_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    state.custom_actions = fs::read(action_library_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<CustomAction>>(&bytes).ok())
        .unwrap_or_else(|| state.custom_actions.clone());
    state
}

pub fn save_state(state: &WorkbenchState) -> Result<()> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut workflow_state = state.clone();
    workflow_state.custom_actions.clear();
    write_json_atomically(&path, &workflow_state)?;
    write_json_atomically(&action_library_path(), &state.custom_actions)?;
    Ok(())
}

fn action_library_path() -> PathBuf {
    state_path().with_file_name("actions.json")
}

fn write_json_atomically<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(temp, path)?;
    Ok(())
}

fn new_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("md-{stamp:x}")
}

#[cfg(test)]
mod tests {
    use super::{
        ActionInput, ActionTarget, CustomAction, ExecutionReport, InputKind, PreviewRow,
        WorkbenchDisplayRow, Workflow, WorkflowBundle, WorkflowStep, append_run_log, build_plan,
        directory_target, execute_workflow, has_workflow_overlap, new_id, path_key,
        preview_workflow, rename_target, reorder_item, sticky_workbench_group,
        validate_bundle_actions, validate_workflow,
    };
    use std::{
        collections::{HashMap, HashSet},
        fs,
        path::{Path, PathBuf},
    };

    #[test]
    fn workflow_overlap_requires_both_same_action_and_same_file() {
        let running = HashMap::from([(
            "run-1".into(),
            (
                HashSet::from(["musicdesk.move_file".into()]),
                HashSet::from([path_key(Path::new(r"music\tone.flac"))]),
            ),
        )]);
        let same_action = HashSet::from(["musicdesk.move_file".into()]);
        let same_file = if cfg!(windows) {
            HashSet::from([path_key(Path::new(r"MUSIC/TONE.FLAC"))])
        } else {
            HashSet::from([path_key(Path::new(r"music\tone.flac"))])
        };
        let other_action = HashSet::from(["musicdesk.copy_file".into()]);
        let other_file = HashSet::from([path_key(Path::new(r"music\two.flac"))]);

        assert!(has_workflow_overlap(&same_action, &same_file, &running));
        assert!(!has_workflow_overlap(&other_action, &same_file, &running));
        assert!(!has_workflow_overlap(&same_action, &other_file, &running));
    }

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
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            category: super::ActionCategory::ObjectAction,
            inputs: vec![ActionInput {
                id: "root".into(),
                label: "目标目录".into(),
                kind: InputKind::Folder,
                required: true,
                default_value: None,
                placeholder: None,
                choices: Vec::new(),
            }],
            outputs: Vec::new(),
            resource_scope: super::ResourceScope::PerFile,
            concurrency_policy: super::ConcurrencyPolicy::SerializeByResource,
            idempotent: false,
            error_policy: super::ErrorPolicy::Stop,
            permissions: vec![super::ActionPermission::FileWrite],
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
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            inputs: Vec::new(),
            category: super::ActionCategory::ObjectAction,
            outputs: Vec::new(),
            resource_scope: super::ResourceScope::PerFile,
            concurrency_policy: super::ConcurrencyPolicy::ParallelSafe,
            idempotent: false,
            error_policy: super::ErrorPolicy::Stop,
            permissions: Vec::new(),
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
    fn flow_import_preflight_rejects_conflicts_before_any_package_changes() {
        let (workflow, action) = sample();
        let mut bundle =
            WorkflowBundle::from_workflow(&workflow, std::slice::from_ref(&action)).unwrap();
        assert!(validate_bundle_actions(&bundle, &[]).is_ok());
        assert!(validate_bundle_actions(&bundle, std::slice::from_ref(&action)).is_ok());

        let mut conflicting = action.clone();
        conflicting.code.push_str("\n// different implementation");
        assert!(validate_bundle_actions(&bundle, &[conflicting]).is_err());

        bundle.custom_actions.push(action);
        assert!(validate_bundle_actions(&bundle, &[]).is_err());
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
        workflow.parallelism = 33;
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
            input: serde_json::json!({ "add": 5 }),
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
        assert_eq!(definitions.len(), 6);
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
            "未接入执行器"
        );
        assert_eq!(
            super::action_execution_status(
                &super::builtin_action_definition("musicdesk.shutdown")
                    .unwrap_or_else(|| sample().1)
            ),
            "未接入执行器"
        );
    }

    #[test]
    fn workflow_bundle_checks_pinned_action_version_and_typed_parameters() {
        let (workflow, action) = sample();
        let mut bundle =
            WorkflowBundle::from_workflow(&workflow, std::slice::from_ref(&action)).unwrap();
        bundle.workflows[0].steps[0].action_version = "2.0.0".into();
        assert!(bundle.validate().is_err());
        bundle.workflows[0].steps[0].action_version = action.version.clone();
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
                default_value: None,
                placeholder: None,
                choices: Vec::new(),
            },
            ActionInput {
                id: "suffix".into(),
                label: "重复".into(),
                kind: InputKind::Text,
                required: false,
                default_value: None,
                placeholder: None,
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
        assert_eq!(sticky_workbench_group(&rows, 120.).unwrap().1, "第二组");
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
            rows: vec![
                PreviewRow {
                    source: PathBuf::from("a.mp3"),
                    target: Some(PathBuf::from("b.mp3")),
                    error: None,
                },
                PreviewRow::failure(PathBuf::from("c.mp3"), "目标已存在".into()),
            ],
            succeeded: 1,
            failed: 1,
        };
        append_run_log(&path, &flow, &report).unwrap();
        append_run_log(&path, &flow, &report).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let value: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(value["flow_name"], "整理");
        assert_eq!(value["files"], 2);
        assert_eq!(value["succeeded"], 1);
        assert_eq!(value["failed"], 1);
        assert_eq!(value["errors"][0], "目标已存在");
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
            default_value: None,
            placeholder: None,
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
            target: super::ActionTarget::AudioFile,
            license: "MIT".into(),
            category: super::ActionCategory::ObjectAction,
            inputs,
            outputs: Vec::new(),
            resource_scope: Default::default(),
            concurrency_policy: Default::default(),
            idempotent: false,
            error_policy: Default::default(),
            permissions: Vec::new(),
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
            default_value: None,
            placeholder: None,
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
}
