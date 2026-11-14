//! Versioned automation workspace data model and portable workflow bundles.
use crate::{theme_color, theme_rgba, ui, workspace::label};
use anyhow::{Context as AnyhowContext, Result, bail};
use gpui::{prelude::*, *};
use gpui_component::{
    StyledExt, button::Button, input::TextInput, popup_menu::PopupMenuExt, scroll::ScrollbarAxis,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const WORKFLOW_FORMAT_VERSION: u32 = 1;

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchAddAction {
    pub index: usize,
}

#[derive(Clone)]
enum WorkbenchDisplayRow {
    Group(String, String, usize),
    Asset(PathBuf, String),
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
    pub(crate) fn render_workbench(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.workbench_state;
        let selected = self.workbench_selected.as_deref();
        let selected_flow = state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == selected)
            .cloned();
        let mut groups =
            std::collections::BTreeMap::<String, (String, Vec<(PathBuf, String)>)>::new();
        let mut assets = state.assets.clone();
        assets.sort_by(|a, b| {
            let key = |path: &PathBuf| {
                if self.workbench_sort_by_format {
                    (
                        path.extension()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_lowercase(),
                        path.to_string_lossy().to_lowercase(),
                    )
                } else {
                    (String::new(), path.to_string_lossy().to_lowercase())
                }
            };
            key(a).cmp(&key(b))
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
                                .w_full()
                                .h(px(40.))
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
                            div()
                                .id(("workbench-asset", index))
                                .w_full()
                                .h(px(40.))
                                .px(px(14.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded(px(6.))
                                .when(selected, |d| d.bg(theme_rgba(0x3984f018, 0x80aef926)))
                                .hover(|style| style.bg(theme_rgba(0x00000008, 0xffffff0a)))
                                .child(ui::icon(
                                    if is_workspace_file(&path)
                                        && !crate::domain::supported_audio_path(&path)
                                    {
                                        "audio-lines"
                                    } else {
                                        "file-audio"
                                    },
                                    15.,
                                    theme_color(0x777b80, 0xa4a7ab),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .text_size(px(12.))
                                        .child(shown),
                                )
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
            .child(
                div()
                    .w_full()
                    .px(px(20.))
                    .py(px(12.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(ui::icon_button("workbench-import-files", "file-input", "导入文件").on_click(
                        cx.listener(|this, _, window, cx| this.workbench_pick_files(window, cx)),
                    ))
                    .child(
                        ui::icon_button("workbench-import-folder", "folder-open", "导入文件夹").on_click(cx.listener(
                            |this, _, window, cx| this.workbench_pick_folder(window, cx),
                        )),
                    )
                    .child(
                        ui::icon_button("workbench-new-flow", "plus", "新建流程").on_click(
                            cx.listener(|this, _, window, cx| this.workbench_add_flow(window, cx)),
                        ),
                    )
                    .child(ui::icon_button("workbench-import-flow", "file-input", "导入流程").on_click(
                        cx.listener(|this, _, window, cx| this.workbench_import_flow(window, cx)),
                    ))
                    .child(ui::icon_button("workbench-export-flow", "file-output", "导出流程").on_click(
                        cx.listener(|this, _, window, cx| this.workbench_export_flow(window, cx)),
                    ))
                    .child(
                        ui::icon_button("workbench-preview", "scan-search", "预览变更").on_click(
                            cx.listener(|this, _, _, cx| this.workbench_make_preview(cx)),
                        ),
                    )
                    .child(ui::icon_button("workbench-sort-type", "arrow-down-a-z", if self.workbench_sort_by_format { "按路径排序" } else { "按文件类型排序" }).when(self.workbench_sort_by_format, |d| d.bg(theme_color(0xeaf1fd, 0x35445d))).on_click(cx.listener(|this, _, _, cx| { this.workbench_sort_by_format = !this.workbench_sort_by_format; cx.notify(); })))
                    .when(!self.workbench_selected_assets.is_empty(), |d| d.child(ui::icon_button("workbench-remove-selection", "trash-2", "移除所选文件").on_click(cx.listener(|this, _, _, cx| { let selected = this.workbench_selected_assets.clone(); this.workbench_state.assets.retain(|path| !selected.contains(path)); this.workbench_selected_assets.clear(); this.workbench_selection_anchor = None; this.workbench_persist(cx); cx.notify(); }))))
                    .child(
                        ui::primary_button("workbench-run", "play", "执行")
                            .on_click(cx.listener(|this, _, _, cx| this.workbench_execute(cx)))
                            .when(self.workbench_busy, |d| d.child(format!("运行中 {} 个", self.workbench_running_actions.len()))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(20.))
                    .pb(px(20.))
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
                            .children(ui::layout_probe("workbench-flow-panel"))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(theme_rgba(0x00000014, 0xffffff18))
                            .child(
                                div()
                                    .px(px(16.))
                                    .py(px(12.))
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!(
                                        "工作文件 · {} · {} 个目录",
                                        state.assets.len(),
                                        state.folders.len()
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .relative()
                                    .size_full()
                                    .child(rows)
                                    .child(self.scrollers.workbench_motion.region(
                                        crate::smooth_scroll::Target::Uniform(
                                            self.scrollers.workbench.clone(),
                                        ),
                                    ))
                                    .child(crate::smooth_scroll::vertical_bar(
                                        &self.scrollers.workbench_bar,
                                        &self.scrollers.workbench,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .when(self.compact_layout, |d| d.w_full().h(px(270.)))
                            .when(!self.compact_layout, |d| d.w(px(320.)))
                            .flex_none()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(theme_rgba(0x00000014, 0xffffff18))
                            .child(
                                div()
                                    .px(px(16.))
                                    .py(px(12.))
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("自动化流程 · {}", state.workflows.len())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .scrollable(ScrollbarAxis::Vertical)
                                    .children(state.workflows.iter().enumerate().map(
                                        |(index, flow)| {
                                            let id = flow.id.clone();
                                            let delete_id = id.clone();
                                            let name = flow.name.clone();
                                            div()
                                                .w_full()
                                                .px(px(12.))
                                                .py(px(8.))
                                                .flex()
                                                .items_center()
                                                .rounded(px(7.))
                                                .when(Some(flow.id.as_str()) == selected, |d| {
                                                    d.bg(theme_rgba(0x3984f018, 0x80aef926))
                                                })
                                                .child(div().flex_1().child(name.clone()))
                                                .child(
                                                    ui::icon_button(
                                                        ("workbench-delete-flow", index),
                                                        "trash-2",
                                                        "删除流程",
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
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
                                                    })),
                                                )
                                                .id(("workbench-flow", index))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.workbench_selected = Some(id.clone());
                                                        this.workbench_selected_step = None;
                                                        this.workbench_editor_open = true;
                                                        let parallelism = this
                                                            .workbench_state
                                                            .workflows
                                                            .iter()
                                                            .find(|flow| flow.id == id)
                                                            .map(|flow| flow.parallelism)
                                                            .unwrap_or(2)
                                                            .to_string();
                                                        this.workbench_parallelism_input.update(
                                                            cx,
                                                            |input, cx| {
                                                                input.set_value(
                                                                    parallelism,
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        );
                                                        this.workbench_name_input.update(
                                                            cx,
                                                            |input, cx| {
                                                                input.set_value(
                                                                    name.clone(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        );
                                                        this.workbench_parameter_input.update(
                                                            cx,
                                                            |input, cx| {
                                                                input.set_value(
                                                                    String::new(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        );
                                                        cx.notify();
                                                    },
                                                ))
                                                .into_any_element()
                                        },
                                    )),
                            )
                            .when_some(
                                selected_flow
                                    .clone()
                                    .filter(|_| self.workbench_editor_open),
                                |d, flow| {
                                let flow_id = flow.id.clone();
                                let steps = flow.steps.clone();
                                let selected_step = self.workbench_selected_step.as_deref();
                                let directory_action = steps.iter().find(|step| Some(step.id.as_str()) == selected_step)
                                    .is_some_and(|step| matches!(step.action_id.as_str(), "musicdesk.move_file" | "musicdesk.copy_file"));
                                let parameter_help = steps.iter().find(|step| Some(step.id.as_str()) == selected_step)
                                    .map(|step| if step.action_id == "musicdesk.rename_file" {
                                        "模板：{title} {artist} {album} {album_artist} {genre} {year} {track} {ext} {format} {filename} {size_bucket} {duration_bucket}"
                                    } else {
                                        "目标路径模板：{album_artist}/{album}/{title}；分类字段含 {format}、{size_bucket}、{duration_bucket}，缺失标签显示“未知”"
                                    })
                                    .unwrap_or("先添加并选择一个步骤");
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
                                                            .child(action_label(&step.action_id)),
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
                                                            this.workbench_selected_step =
                                                                Some(id.clone());
                                                            let value = step
                                                                .parameters
                                                                .get("pattern")
                                                                .or_else(|| {
                                                                    step.parameters
                                                                        .get("destination")
                                                                })
                                                                .and_then(serde_json::Value::as_str)
                                                                .unwrap_or_default()
                                                                .to_string();
                                                            this.workbench_parameter_input.update(
                                                                cx,
                                                                |input, cx| {
                                                                    input.set_value(
                                                                        value, window, cx,
                                                                    )
                                                                },
                                                            );
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .into_any_element()
                                            },
                                        ))
                                        .child(
                                            Button::new("workbench-add-action")
                                                .icon(gpui_component::Icon::default().path("icons/plus.svg"))
                                                .label("添加动作")
                                                .popup_menu(|mut menu, _, _| {
                                                    menu = menu.menu_with_check("重命名文件", false, Box::new(WorkbenchAddAction { index: 0 }));
                                                    menu = menu.menu_with_check("复制文件", false, Box::new(WorkbenchAddAction { index: 1 }));
                                                    menu.menu_with_check("移动文件", false, Box::new(WorkbenchAddAction { index: 2 }))
                                                }),
                                        )
                                        .child(div().flex().gap_2()
                                            .child(TextInput::new(&self.workbench_parameter_input).w_full())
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
                                    .children(self.workbench_preview.iter().take(200).map(|row| {
                                        div()
                                            .w_full()
                                            .px(px(12.))
                                            .py(px(5.))
                                            .text_size(px(11.))
                                            .text_ellipsis()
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
            .when(self.workbench_editor_open, |d| {
                d.child(self.render_workflow_editor(cx))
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
        let selected_step = self.workbench_selected_step.clone();
        let selected_action = steps
            .iter()
            .find(|step| Some(step.id.as_str()) == selected_step.as_deref())
            .cloned();
        let parameter_help = selected_action
            .as_ref()
            .map(|step| {
                if step.action_id == "musicdesk.rename_file" {
                    "可用：{title} {artist} {album} {album_artist} {genre} {year} {track} {ext} {format} {filename} {size_bucket} {duration_bucket}"
                } else {
                    "目标模板可用：{album_artist}/{album}/{title}，缺失标签显示“未知”"
                }
            })
            .unwrap_or("选择一个步骤以编辑参数");

        div()
            .id("workbench-editor-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .px(px(16.))
            .bg(rgba(0x00000090))
            .child(
                div()
                    .id("workbench-editor-modal")
                    .children(ui::layout_probe("workbench-editor-modal"))
                    .w_full()
                    .max_w(px(660.))
                    .h(px(500.))
                    .max_h(px(520.))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(crate::workspace::line())
                    .bg(theme_color(0xf7f8fa, 0x242528))
                    .shadow_md()
                    .child(
                        div()
                            .w_full()
                            .px(px(20.))
                            .py(px(14.))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(crate::workspace::line())
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("编辑自动化流程"),
                            )
                            .child(
                                ui::icon_button("workbench-editor-close", "x", "关闭编辑器")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workbench_editor_open = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div().flex_1().min_h_0().overflow_hidden().child(
                            div()
                                .w_full()
                                .h_full()
                                .px(px(20.))
                                .py(px(14.))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .scrollable(ScrollbarAxis::Vertical)
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_end()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(220.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(label("流程名称"))
                                                .child(
                                                    TextInput::new(&self.workbench_name_input)
                                                        .w_full(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(170.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(label("文件并行度（1–32）"))
                                                .child(
                                                    TextInput::new(
                                                        &self.workbench_parallelism_input,
                                                    )
                                                    .w_full(),
                                                ),
                                        ),
                                )
                                .child(label("按顺序执行的动作"))
                                .children(steps.into_iter().enumerate().map(|(index, step)| {
                                    let step_data = step.clone();
                                    let step_id = step.id.clone();
                                    let remove_id = step.id.clone();
                                    let up_id = step.id.clone();
                                    let down_id = step.id.clone();
                                    let active = selected_step.as_deref() == Some(step.id.as_str());
                                    div()
                                        .id(("workbench-editor-step", index))
                                        .w_full()
                                        .px(px(9.))
                                        .py(px(4.))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .rounded(px(7.))
                                        .when(active, |d| d.bg(theme_rgba(0x3984f018, 0x80aef926)))
                                        .child(div().flex_1().text_ellipsis().child(format!(
                                            "{}. {}",
                                            index + 1,
                                            action_label(&step.action_id)
                                        )))
                                        .child(
                                            ui::icon_button(
                                                ("editor-step-up", index),
                                                "arrow-up",
                                                "上移",
                                            )
                                            .on_click(
                                                cx.listener({
                                                    let flow_id = flow_id.clone();
                                                    move |this, _, _, cx| {
                                                        this.workbench_move_step(
                                                            &flow_id, &up_id, false, cx,
                                                        )
                                                    }
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui::icon_button(
                                                ("editor-step-down", index),
                                                "arrow-down",
                                                "下移",
                                            )
                                            .on_click(
                                                cx.listener({
                                                    let flow_id = flow_id.clone();
                                                    move |this, _, _, cx| {
                                                        this.workbench_move_step(
                                                            &flow_id, &down_id, true, cx,
                                                        )
                                                    }
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui::icon_button(
                                                ("editor-step-remove", index),
                                                "x",
                                                "移除动作",
                                            )
                                            .on_click(
                                                cx.listener({
                                                    let flow_id = flow_id.clone();
                                                    move |this, _, _, cx| {
                                                        this.workbench_remove_step(
                                                            &flow_id, &remove_id, cx,
                                                        )
                                                    }
                                                }),
                                            ),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.workbench_selected_step = Some(step_id.clone());
                                            let value = step_data
                                                .parameters
                                                .get("pattern")
                                                .or_else(|| step.parameters.get("destination"))
                                                .and_then(serde_json::Value::as_str)
                                                .unwrap_or_default()
                                                .to_string();
                                            this.workbench_parameter_input
                                                .update(cx, |input, cx| {
                                                    input.set_value(value, window, cx)
                                                });
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                }))
                                .child(
                                    Button::new("workbench-editor-add-action")
                                        .icon(
                                            gpui_component::Icon::default().path("icons/plus.svg"),
                                        )
                                        .label("添加动作")
                                        .popup_menu(|mut menu, _, _| {
                                            menu = menu.menu_with_check(
                                                "重命名文件",
                                                false,
                                                Box::new(WorkbenchAddAction { index: 0 }),
                                            );
                                            menu = menu.menu_with_check(
                                                "复制文件",
                                                false,
                                                Box::new(WorkbenchAddAction { index: 1 }),
                                            );
                                            menu.menu_with_check(
                                                "移动文件",
                                                false,
                                                Box::new(WorkbenchAddAction { index: 2 }),
                                            )
                                        }),
                                )
                                .when_some(selected_action, |d, step| {
                                    let directory_action = matches!(
                                        step.action_id.as_str(),
                                        "musicdesk.move_file" | "musicdesk.copy_file"
                                    );
                                    d.child(label(if step.action_id == "musicdesk.rename_file" {
                                        "文件名模板"
                                    } else {
                                        "目标文件夹"
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                TextInput::new(&self.workbench_parameter_input)
                                                    .w_full(),
                                            )
                                            .when(directory_action, |d| {
                                                d.child(
                                                    ui::icon_button(
                                                        "workbench-editor-pick-destination",
                                                        "folder-open",
                                                        "选择目标文件夹",
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.workbench_pick_destination(window, cx)
                                                    })),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(theme_color(0x777b80, 0xa4a7ab))
                                            .child(parameter_help),
                                    )
                                    .child(
                                        ui::button(
                                            "workbench-editor-save-parameter",
                                            "保存步骤参数",
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.workbench_save_parameter(cx)
                                            }),
                                        ),
                                    )
                                }),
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
                                    this.workbench_editor_open = false;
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
                                        if let Some(flow) = this
                                            .workbench_state
                                            .workflows
                                            .iter_mut()
                                            .find(|flow| flow.id == flow_id)
                                        {
                                            flow.name = name;
                                            flow.parallelism = parallelism;
                                        }
                                        this.workbench_persist(cx);
                                        this.workbench_editor_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn workbench_persist(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = save_state(&self.workbench_state) {
            self.show_toast(&format!("工作台保存失败：{error}"), true, cx);
        }
    }

    pub(crate) fn workbench_add_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flow = Workflow::default();
        self.workbench_selected = Some(flow.id.clone());
        self.workbench_selected_step = None;
        self.workbench_editor_open = true;
        self.workbench_state.workflows.push(flow);
        self.workbench_name_input
            .update(cx, |input, cx| input.set_value("新建流程", window, cx));
        self.workbench_parallelism_input
            .update(cx, |input, cx| input.set_value("2", window, cx));
        self.workbench_persist(cx);
        cx.notify();
    }

    pub(crate) fn workbench_add_selected_action(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(flow_id) = self.workbench_selected.clone() else {
            return;
        };
        let action_id = match index {
            0 => "musicdesk.rename_file",
            1 => "musicdesk.copy_file",
            2 => "musicdesk.move_file",
            _ => return,
        };
        self.workbench_add_step(&flow_id, action_id, cx);
    }

    fn workbench_add_step(&mut self, flow_id: &str, action_id: &str, cx: &mut Context<Self>) {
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
            let step = WorkflowStep {
                action_id: action_id.into(),
                parameters,
                ..Default::default()
            };
            flow.steps.push(step);
        }
        self.workbench_selected_step = None;
        self.workbench_preview.clear();
        self.workbench_persist(cx);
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

    fn workbench_save_parameter(&mut self, cx: &mut Context<Self>) {
        let Some(flow_id) = self.workbench_selected.as_deref() else {
            return;
        };
        let Some(step_id) = self.workbench_selected_step.as_deref() else {
            return;
        };
        let value = self.workbench_parameter_input.read(cx).value().to_string();
        if let Some(step) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|flow| flow.id == flow_id)
            .and_then(|flow| flow.steps.iter_mut().find(|step| step.id == step_id))
        {
            let key = if step.action_id == "musicdesk.rename_file" {
                "pattern"
            } else {
                "destination"
            };
            step.parameters.insert(key.into(), value.into());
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
                    this.workbench_parameter_input
                        .update(cx, |input, cx| input.set_value(value, window, cx));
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
        let task = self
            .runtime
            .spawn_blocking(move || preview_workflow(&files, &flow));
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

    fn workbench_execute(&mut self, cx: &mut Context<Self>) {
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
        let files = self.workbench_execution_files();
        if files.is_empty() {
            self.show_toast("工作台中没有可执行的文件", false, cx);
            return;
        }
        let actions: HashSet<String> = flow
            .steps
            .iter()
            .filter(|step| step.enabled)
            .map(|step| step.action_id.clone())
            .collect();
        let objects: HashSet<String> = files.iter().map(|path| path_key(path)).collect();
        let conflicts = has_workflow_overlap(&actions, &objects, &self.workbench_running_actions);
        if conflicts {
            self.workbench_pending_run = Some((flow, files));
            cx.notify();
            return;
        }
        self.workbench_launch(flow, files, cx);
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
            self.workbench_launch(flow, files, cx);
        }
    }

    fn workbench_launch(&mut self, flow: Workflow, files: Vec<PathBuf>, cx: &mut Context<Self>) {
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
        let task = self
            .runtime
            .spawn_blocking(move || execute_workflow(&files, &flow));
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
                            let mut conflict = false;
                            for action in bundle.custom_actions {
                                if let Some(existing) = this
                                    .workbench_state
                                    .custom_actions
                                    .iter()
                                    .find(|item| item.id == action.id)
                                {
                                    if existing != &action {
                                        conflict = true;
                                        break;
                                    }
                                } else {
                                    this.workbench_state.custom_actions.push(action);
                                }
                            }
                            if conflict {
                                this.show_toast(
                                    "流程包含有内容不同的同 ID 动作，请先在动作管理中处理冲突",
                                    true,
                                    cx,
                                );
                            } else {
                                for mut flow in bundle.workflows {
                                    if this
                                        .workbench_state
                                        .workflows
                                        .iter()
                                        .any(|item| item.id == flow.id)
                                    {
                                        flow.id = new_id();
                                    }
                                    this.workbench_selected = Some(flow.id.clone());
                                    this.workbench_state.workflows.push(flow);
                                }
                                this.workbench_persist(cx);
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

fn action_label(id: &str) -> &'static str {
    match id {
        "musicdesk.rename_file" => "重命名文件",
        "musicdesk.move_file" => "移动到目录",
        "musicdesk.copy_file" => "复制到目录",
        _ => "未支持的动作",
    }
}

fn preview_workflow(files: &[PathBuf], flow: &Workflow) -> Vec<PreviewRow> {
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
            let result = match step.action_id.as_str() {
                "musicdesk.rename_file" => {
                    rename_target(&current, step, &metadata, duration_seconds, size_bytes)
                }
                "musicdesk.move_file" => directory_target(
                    &current,
                    step,
                    true,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                ),
                "musicdesk.copy_file" => directory_target(
                    &current,
                    step,
                    false,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                ),
                other => Err(anyhow::anyhow!("动作尚未接入执行器：{other}")),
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
                    error = Some(reason.to_string());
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

fn build_plan(files: &[PathBuf], flow: &Workflow) -> Result<Vec<PlannedFile>> {
    let rows = preview_workflow(files, flow);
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
            let (target, move_source) = match step.action_id.as_str() {
                "musicdesk.rename_file" => {
                    rename_target(&current, step, &metadata, duration_seconds, size_bytes)?
                }
                "musicdesk.move_file" => directory_target(
                    &current,
                    step,
                    true,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                )?,
                "musicdesk.copy_file" => directory_target(
                    &current,
                    step,
                    false,
                    &metadata,
                    duration_seconds,
                    size_bytes,
                )?,
                other => bail!("动作尚未接入执行器：{other}"),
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

fn rename_target(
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

fn directory_target(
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

fn execute_workflow(files: &[PathBuf], flow: &Workflow) -> Result<ExecutionReport> {
    let plans = build_plan(files, flow)?;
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
    Ok(ExecutionReport {
        rows,
        succeeded,
        failed,
    })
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
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "新建流程".into(),
            parallelism: 2,
            enabled: false,
            steps: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkflowStep {
    pub id: String,
    pub action_id: String,
    pub enabled: bool,
    pub parameters: serde_json::Map<String, serde_json::Value>,
    pub on_error: ErrorPolicy,
}

impl Default for WorkflowStep {
    fn default() -> Self {
        Self {
            id: new_id(),
            action_id: String::new(),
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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub inputs: Vec<ActionInput>,
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionInput {
    pub id: String,
    pub label: String,
    pub kind: InputKind,
    pub required: bool,
    pub default_value: Option<String>,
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
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowBundle {
    pub format_version: u32,
    pub workflows: Vec<Workflow>,
    /// Only custom actions referenced by bundled workflows are included.
    pub custom_actions: Vec<CustomAction>,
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
            .filter(|action| referenced.contains(action.id.as_str()))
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

pub fn validate_workflow(workflow: &Workflow, action_ids: &HashSet<&str>) -> Result<()> {
    validate_id(&workflow.id, "流程")?;
    if workflow.name.trim().is_empty() {
        bail!("流程名称不能为空");
    }
    if !(1..=32).contains(&workflow.parallelism) {
        bail!("流程并行度必须在 1 到 32 之间");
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
    }
    Ok(())
}

fn validate_action(action: &CustomAction) -> Result<()> {
    validate_id(&action.id, "动作")?;
    if action.name.trim().is_empty() || action.version.trim().is_empty() {
        bail!("自定义动作需要名称和版本");
    }
    if action.code.trim().is_empty() {
        bail!("自定义动作代码不能为空：{}", action.name);
    }
    let mut input_ids = HashSet::new();
    for input in &action.inputs {
        validate_id(&input.id, "参数")?;
        if input.label.trim().is_empty() || !input_ids.insert(input.id.as_str()) {
            bail!("动作参数名称不能为空且 ID 不能重复：{}", action.name);
        }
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

pub fn state_path() -> PathBuf {
    directories::ProjectDirs::from("com", "MusicDesk", "MusicDesk")
        .map(|dirs| dirs.data_local_dir().join("workbench.json"))
        .unwrap_or_else(|| PathBuf::from("workbench.json"))
}

pub fn load_state() -> WorkbenchState {
    fs::read(state_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_state(state: &WorkbenchState) -> Result<()> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(state)?)?;
    if path.exists() {
        fs::remove_file(&path)?;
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
        ActionInput, CustomAction, InputKind, Workflow, WorkflowBundle, WorkflowStep, build_plan,
        directory_target, execute_workflow, has_workflow_overlap, new_id, path_key,
        preview_workflow, rename_target, validate_workflow,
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

    fn sample() -> (Workflow, CustomAction) {
        let action = CustomAction {
            id: "user.organize_by_year".into(),
            name: "按年份归档".into(),
            version: "1.0.0".into(),
            description: "根据元数据移动文件".into(),
            inputs: vec![ActionInput {
                id: "root".into(),
                label: "目标目录".into(),
                kind: InputKind::Folder,
                required: true,
                default_value: None,
            }],
            code: "export async function run(ctx, input) { return ctx.move(input.root); }".into(),
        };
        let workflow = Workflow {
            id: "weekly-cleanup".into(),
            name: "每周整理".into(),
            parallelism: 4,
            steps: vec![WorkflowStep {
                action_id: action.id.clone(),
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
            inputs: Vec::new(),
            code: "export async function run() {}".into(),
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
        let plan = build_plan(std::slice::from_ref(&source), &flow).unwrap();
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
        let rows = preview_workflow(&[first.clone(), second.clone()], &flow);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.error.is_some()));
        assert!(build_plan(&[first, second], &flow).is_err());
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
        assert!(execute_workflow(std::slice::from_ref(&source), &flow).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(
            fs::read(destination.join("song.mp3")).unwrap(),
            b"keep existing"
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
