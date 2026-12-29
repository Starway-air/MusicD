use super::action_source::{self, PortCompatibility};
use super::auto_layout::{self, Rect};
use super::input_defaults::InputEditorScope;
use super::{
    ActionInput, ActionOutput, CustomAction, FlowViewMode, InputKind, WorkFilePolicy,
    WorkbenchBindEdge, WorkbenchDragPreview, WorkbenchReorderDrag, WorkbenchReorderKind,
    WorkbenchSetChoice, WorkbenchSetFilePolicy, WorkbenchSetFlowInputKind, WorkbenchSetTrigger,
    WorkbenchTriggerAction, Workflow, WorkflowStep, draft, input_kind_label, input_validation,
    label, resolve_action, revision_label, step_parameter_help, ui, validation_field,
    workbench_add_action_controls, workflow_action_inputs,
};
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{Selectable, popup_menu::PopupMenuExt, scroll::Scrollbar};
use std::collections::{HashMap, HashSet};

struct FlowIssue {
    message: String,
    step: Option<String>,
    action: Option<String>,
}

#[derive(Clone)]
struct NodeGeometry {
    step_index: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inputs: Vec<ActionInput>,
    outputs: Vec<(ActionOutput, String)>,
    collapsible: usize,
    pinned_inputs: usize,
    expanded: bool,
}

fn output_display_label(action: &CustomAction, out: &ActionOutput) -> String {
    action
        .output_labels
        .get(&out.id)
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| out.id.clone())
}

const NODE_HEADER_H: f32 = 42.0;
const NODE_PORTS_TOP: f32 = NODE_HEADER_H + 9.;
const NODE_PORT_ROW_H: f32 = 24.0;
const NODE_PAD_BOTTOM: f32 = 14.0;

struct GraphPorts<'a> {
    edges: &'a [super::WorkflowEdge],
    expanded: &'a HashSet<String>,
    wiring: Option<(usize, InputKind)>,
}

fn compute_graph_layout(
    flow: &Workflow,
    revisions: &[CustomAction],
    available_w: f32,
    ports: GraphPorts<'_>,
) -> (f32, f32, Vec<NodeGeometry>) {
    let mut nodes = Vec::with_capacity(flow.steps.len());
    let mut phases = Vec::with_capacity(flow.steps.len());
    for (index, step) in flow.steps.iter().enumerate() {
        let action = resolve_action(step, revisions);
        phases.push(auto_layout::phase(action));
        let expanded = ports.expanded.contains(&step.id);
        let mut inputs = Vec::new();
        let mut optional = Vec::new();
        if let Some(action) = action {
            for input in &action.inputs {
                let folded = super::is_advanced_input(input)
                    && !ports
                        .edges
                        .iter()
                        .any(|edge| edge.to_step_id == step.id && edge.to_input == input.id)
                    && !ports.wiring.is_some_and(|(source, kind)| {
                        source < index
                            && action_source::check_port_compatibility(kind, input.kind).is_usable()
                    });
                if folded {
                    optional.push(input.clone());
                } else {
                    inputs.push(input.clone());
                }
            }
        }
        let collapsible = optional.len();
        let pinned_inputs = inputs.len();
        if expanded {
            inputs.extend(optional);
        }
        let outputs: Vec<(ActionOutput, String)> = action
            .map(|a| {
                a.outputs
                    .iter()
                    .map(|o| (o.clone(), output_display_label(a, o)))
                    .collect()
            })
            .unwrap_or_default();
        let rows = (inputs.len() + usize::from(collapsible > 0))
            .max(outputs.len())
            .max(1);
        let h = NODE_PORTS_TOP + rows as f32 * NODE_PORT_ROW_H + NODE_PAD_BOTTOM;
        let label_width = |text: &str| {
            text.chars()
                .map(|ch| if ch.is_ascii() { 6. } else { 11. })
                .sum::<f32>()
        };
        let ports_width = inputs
            .iter()
            .map(|input| label_width(&input.label))
            .chain(outputs.iter().map(|(_, label)| label_width(label)))
            .fold(0., f32::max);
        let title_width = label_width(&revision_label(step, revisions)) + 106.;
        let w = (2. * ports_width + 62.)
            .max(title_width)
            .clamp(188., (available_w - 48.).clamp(188., 356.));
        nodes.push(NodeGeometry {
            step_index: index,
            x: 0.,
            y: 0.,
            w,
            h,
            inputs,
            outputs,
            collapsible,
            pinned_inputs,
            expanded,
        });
    }

    let layers = auto_layout::layers(flow, ports.edges, &phases);
    let mut rectangles: Vec<_> = nodes
        .iter()
        .map(|node| Rect {
            x: 0.,
            y: 0.,
            w: node.w,
            h: node.h,
        })
        .collect();
    auto_layout::place_layers(&layers, &mut rectangles, flow, available_w);
    for (node, rectangle) in nodes.iter_mut().zip(rectangles) {
        node.x = rectangle.x;
        node.y = rectangle.y;
    }

    let max_right = nodes.iter().map(|n| n.x + n.w).fold(0.0_f32, f32::max);
    let max_bottom = nodes.iter().map(|n| n.y + n.h).fold(0.0_f32, f32::max);
    let content_w = (max_right + 24.0).max(available_w);
    let content_h = (max_bottom + 24.0).max(240.0);
    (content_w, content_h, nodes)
}

fn input_port_anchor(node: &NodeGeometry, input_index: usize) -> Point<Pixels> {
    point(
        px(node.x),
        px(node.y + NODE_PORTS_TOP + input_index as f32 * NODE_PORT_ROW_H + NODE_PORT_ROW_H * 0.5),
    )
}

fn output_port_anchor(node: &NodeGeometry, output_index: usize) -> Point<Pixels> {
    point(
        px(node.x + node.w),
        px(node.y + NODE_PORTS_TOP + output_index as f32 * NODE_PORT_ROW_H + NODE_PORT_ROW_H * 0.5),
    )
}

fn compat_badge_colors(compat: PortCompatibility) -> (Rgba, Rgba) {
    match compat {
        PortCompatibility::Exact => (ui::tokens::success(), ui::tokens::accent_soft()),
        PortCompatibility::MapItems => (ui::tokens::accent(), ui::tokens::accent_soft()),
        PortCompatibility::Coerce => (ui::tokens::warning(), ui::tokens::subtle()),
        PortCompatibility::Incompatible(_) => (ui::tokens::danger(), ui::tokens::subtle()),
    }
}

impl crate::MusicDesk {
    fn flow_inspector_layout_width(&self, compact: bool) -> f32 {
        if compact {
            let maximum = (self.workspace_width * 0.49).clamp(224., 308.);
            return self.workbench_ui.flow_inspector_width.clamp(212., maximum);
        }
        let chat_width = if self.workbench_chat_open && self.workspace_width >= 1060. {
            self.workbench_ui.chat_drawer_width + 8.
        } else {
            0.
        };
        self.workbench_ui
            .flow_inspector_width
            .clamp(260., (self.workspace_width - chat_width - 280.).max(260.))
    }

    fn step_field_error(
        &self,
        step: &WorkflowStep,
        input: &ActionInput,
        cx: &App,
    ) -> Option<String> {
        let value = step.parameters.get(&input.id);
        if value.is_some_and(|value| {
            draft::runtime_binding(value).is_some() || draft::step_output_binding(value).is_some()
        }) {
            return None;
        }
        let result = self
            .workbench_step_fields(step)
            .and_then(|fields| fields.get(&input.id))
            .map_or_else(
                || input_validation::validate_field(input, value),
                |field| {
                    input_validation::field_value(input, field.read(cx).value().as_ref())
                        .map(|_| ())
                },
            );
        result.err().map(|error| format!("{error:#}"))
    }

    fn flow_issues(
        &self,
        flow: &Workflow,
        revisions: &[CustomAction],
        heads: &[CustomAction],
        cx: &App,
    ) -> Vec<FlowIssue> {
        let mut issues = Vec::new();
        for step in &flow.steps {
            let mut push = |message: String, action: Option<String>| {
                issues.push(FlowIssue {
                    message: format!("{} · {message}", revision_label(step, revisions)),
                    step: Some(step.id.clone()),
                    action,
                });
            };
            let Some(action) = resolve_action(step, revisions) else {
                push(
                    format!("找不到动作修订 {} {}", step.action_id, step.action_version),
                    None,
                );
                continue;
            };
            if let Err(error) = super::validate_action(action) {
                let target = heads
                    .iter()
                    .any(|head| head.id == action.id && head.version == action.version)
                    .then(|| action.id.clone());
                push(format!("动作定义无效：{error:#}"), target);
            } else if step.enabled
                && let Some(reason) = super::action_block_reason(action)
            {
                push(reason.to_owned(), None);
            }
            for input in &action.inputs {
                if let Some(error) = self.step_field_error(step, input, cx) {
                    push(format!("{}：{error}", input.label), None);
                }
            }
            for key in step.parameters.keys() {
                if !action.inputs.iter().any(|input| input.id == *key) {
                    push(format!("未声明的参数：{key}"), None);
                }
            }
        }
        let name_error = self.workbench_name_input.read(cx).value().trim().is_empty();
        let parallelism_error = !self
            .workbench_parallelism_input
            .read(cx)
            .value()
            .parse::<usize>()
            .is_ok_and(|value| (1..=64).contains(&value));
        let input_error = self
            .workbench_flow_inputs_from_editor(cx)
            .err()
            .map(|error| format!("运行输入定义：{error:#}"));
        issues.extend(
            [
                name_error.then(|| "流程名称不能为空".to_owned()),
                parallelism_error.then(|| "流程并行线程数必须在 1 到 64 之间".to_owned()),
                input_error,
            ]
            .into_iter()
            .flatten()
            .map(|message| FlowIssue {
                message,
                step: None,
                action: None,
            }),
        );
        if issues.is_empty()
            && let Ok(current) = self.editor_flow(cx)
            && let Err(error) = draft::check_bindings(&current, revisions)
        {
            issues.push(FlowIssue {
                message: format!("接口连线：{error:#}"),
                step: None,
                action: None,
            });
        }
        issues
    }

    fn render_flow_issues(&self, issues: &[FlowIssue], cx: &mut Context<Self>) -> Div {
        let open = self.workbench_ui.flow_issues_open;
        div()
            .w_full()
            .flex_none()
            .px_3()
            .py_1()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .border_b_1()
            .border_color(ui::tokens::border())
            .child(if issues.is_empty() {
                div()
                    .text_size(px(12.))
                    .text_color(ui::tokens::success())
                    .child("配置校验通过")
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .child(
                        div()
                            .id("flow-validation-toggle")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                            .bg(ui::tokens::subtle())
                            .border_1()
                            .border_color(ui::tokens::danger())
                            .hover(|s| s.bg(ui::tokens::inset()))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui::tokens::danger())
                            .child(ui::icon("info", 14., ui::tokens::danger()))
                            .child(format!("发现 {} 处配置问题", issues.len()))
                            .child(ui::icon(
                                if open { "chevron-up" } else { "chevron-down" },
                                14.,
                                ui::tokens::danger(),
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workbench_ui.flow_issues_open =
                                    !this.workbench_ui.flow_issues_open;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            })
            .when(open && !issues.is_empty(), |panel| {
                panel.child(
                    div()
                        .id("flow-validation-issues")
                        .w_full()
                        .max_h(px(126.))
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(issues.iter().enumerate().map(|(index, issue)| {
                            let action = issue.action.clone();
                            let step = issue.step.clone();
                            let target = if action.is_some() {
                                "定位动作"
                            } else {
                                "定位步骤"
                            };
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_size(px(12.))
                                        .text_color(ui::tokens::danger())
                                        .child(issue.message.clone()),
                                )
                                .when(step.is_some(), |row| {
                                    row.child(
                                        ui::icon_button(
                                            ("flow-validation-target", index),
                                            "crosshair",
                                            target,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                if let Some(action) = &action {
                                                    this.workbench_show_catalog(cx);
                                                    this.workbench_select_action(
                                                        action, window, cx,
                                                    );
                                                } else if let Some(step) = &step {
                                                    this.workbench_focus_issue_step(
                                                        step, window, cx,
                                                    );
                                                }
                                            }),
                                        ),
                                    )
                                })
                        })),
                )
            })
    }

    pub(super) fn workbench_focus_issue_step(
        &mut self,
        step: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workbench_selected_step.as_deref() != Some(step) {
            if let Some(previous) = self.workbench_selected_step.clone()
                && !self.workbench_save_parameter(cx)
            {
                self.workbench_ui.pending_step_fields.insert(
                    previous,
                    std::mem::take(&mut self.workbench_parameter_inputs),
                );
            }
            self.workbench_select_step(step, window, cx);
        }
        self.workbench_ui.flow_inspector_open = true;
        self.workbench_flow_show_inputs = false;
        cx.notify();
    }

    pub(super) fn render_workflow_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| Some(flow.id.as_str()) == self.workbench_selected.as_deref())
        else {
            return div().into_any_element();
        };
        let revisions = self.workbench_action_revisions();
        let selected = flow
            .steps
            .iter()
            .position(|step| Some(step.id.as_str()) == self.workbench_selected_step.as_deref());
        let compact =
            self.compact_layout || (self.workbench_chat_open && self.workspace_width < 1095.);
        let stacked_graph = self.workspace_width < 480.
            || (self.workbench_chat_open && self.workspace_width < 1180.);
        let section = self.workbench_flow_show_inputs;
        let view_mode = self.workbench_ui.flow_view_mode;
        let actions = self.workbench_action_library_items();
        let issues = self.flow_issues(flow, &revisions, &actions, cx);
        let invalid_steps = issues
            .iter()
            .filter_map(|issue| issue.step.as_deref())
            .collect::<std::collections::HashSet<_>>();
        let selected_step = selected.and_then(|index| flow.steps.get(index));

        let step_pane: AnyElement = match view_mode {
            FlowViewMode::Graph => self.render_flowchart_canvas(
                flow,
                selected,
                &revisions,
                &invalid_steps,
                compact,
                stacked_graph,
                cx,
            ),
            FlowViewMode::List => div()
                .w(px(if compact { 216. } else { 290. }))
                .flex_none()
                .min_h_0()
                .h_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_r_1()
                .border_color(ui::tokens::border())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("流程步骤"),
                        )
                        .child(label(format!("{} 个", flow.steps.len()))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .overflow_hidden()
                        .children(ui::layout_probe("workbench-editor-step-list"))
                        .child(
                            div()
                                .id("flow-step-viewport")
                                .track_scroll(&self.scrollers.workbench_steps)
                                .overflow_y_scrollbar()
                                .size_full()
                                .child(
                                    div()
                                        .w_full()
                                        .min_h_full()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .when(flow.steps.is_empty(), |list| {
                                            list.child(ui::empty_state(
                                                "blocks",
                                                "暂无步骤",
                                                "下方选择动作加入流程，支持拖动调整顺序。",
                                            ))
                                        })
                                        .children(flow.steps.iter().enumerate().map(|(index, step)| {
                                            self.render_flow_step(flow, step, index, &revisions, invalid_steps.contains(step.id.as_str()), cx)
                                        }))
                                        .when(flow.steps.len() >= 2, |list| {
                                            let flow_id = flow.id.clone();
                                            let is_tail_hover = self
                                                .workbench_ui
                                                .step_drag_hover
                                                .as_ref()
                                                .is_some_and(|(id, _)| id == "__tail__");
                                            list.child(
                                                div()
                                                    .id("flow-step-tail-drop")
                                                    .w_full()
                                                    .flex_1()
                                                    .min_h(px(36.))
                                                    .border_t_2()
                                                    .border_color(if is_tail_hover {
                                                        ui::tokens::accent()
                                                    } else {
                                                        rgba(0x00000000)
                                                    })
                                                    .when(is_tail_hover, |d| {
                                                        d.bg(ui::tokens::accent_soft())
                                                    })
                                                    .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                                                        d.border_color(ui::tokens::accent())
                                                            .bg(ui::tokens::accent_soft())
                                                    })
                                                    .on_drop(cx.listener(
                                                        move |this, drag: &WorkbenchReorderDrag, _, cx| {
                                                            if drag.kind
                                                                == WorkbenchReorderKind::Step(
                                                                    flow_id.clone(),
                                                                )
                                                            {
                                                                cx.stop_propagation();
                                                                this.workbench_reorder_step_to_end(
                                                                    &flow_id, &drag.id, cx,
                                                                );
                                                            }
                                                        },
                                                    )),
                                            )
                                        }),
                                ),
                        )
                        .child(Scrollbar::vertical(&self.scrollers.workbench_steps)),
                )
                .child(div().flex_none().flex().flex_wrap().gap_1().children(
                    workbench_add_action_controls("flow-insert-action", selected, compact, cx),
                ))
                .into_any_element(),
        };

        let inspector_open =
            view_mode == FlowViewMode::List || self.workbench_ui.flow_inspector_open;
        let inspector_w = self.flow_inspector_layout_width(compact);
        let stacked_h = (self.workspace_height * 0.38).clamp(160., 240.);
        let inspector_pane = div()
            .map(|d| match view_mode {
                FlowViewMode::Graph if stacked_graph => d
                    .w_full()
                    .h(px(stacked_h))
                    .flex_none()
                    .border_t_1()
                    .border_color(ui::tokens::border()),
                FlowViewMode::Graph => d
                    .w(px(inspector_w))
                    .flex_none()
                    .h_full()
                    .border_l_1()
                    .border_color(ui::tokens::border()),
                FlowViewMode::List => d.flex_1().min_w_0().h_full(),
            })
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(ui::control_track().children(
                        [(false, "步骤参数"), (true, "运行输入")].into_iter().map(
                            |(inputs, title)| {
                                ui::track_segment(
                                    if inputs {
                                        "flow-tab-inputs"
                                    } else {
                                        "flow-tab-step"
                                    },
                                    title,
                                    section == inputs,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.workbench_flow_show_inputs = inputs;
                                        cx.notify();
                                    },
                                ))
                            },
                        ),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .children(ui::layout_probe(if section {
                        "workbench-editor-runtime-panel"
                    } else {
                        "workbench-editor-parameter-panel"
                    }))
                    .child(if section {
                        self.render_flow_input_form(cx)
                    } else if let Some(step) = selected_step {
                        self.render_flow_step_detail(
                            flow,
                            step,
                            selected,
                            &revisions,
                            view_mode == FlowViewMode::Graph,
                            stacked_graph,
                            compact,
                            cx,
                        )
                    } else {
                        ui::empty_state(
                            "sliders-horizontal",
                            "未选择步骤",
                            if view_mode == FlowViewMode::Graph {
                                "点击节点卡片编辑参数与接口连线"
                            } else {
                                "选择左侧步骤编辑参数与上游绑定"
                            },
                        )
                        .into_any_element()
                    }),
            );

        div()
            .id("workbench-editor-modal")
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(ui::layout_probe("workbench-editor-modal"))
            .child(self.render_flow_identity(flow, view_mode, cx))
            .child(self.render_flow_issues(&issues, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .when(view_mode == FlowViewMode::Graph && stacked_graph, |d| {
                        d.flex_col()
                    })
                    .child(step_pane)
                    .when(
                        inspector_open && view_mode == FlowViewMode::Graph && !stacked_graph,
                        |d| {
                            d.child(
                                div()
                                    .id("wb-flow-inspector-splitter")
                                    .w(px(8.))
                                    .h_full()
                                    .flex_none()
                                    .cursor(CursorStyle::ResizeLeftRight)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(ui::tokens::subtle()))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.workbench_ui.active_splitter =
                                                Some(super::WorkbenchSplitter::FlowInspector);
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(2.))
                                            .h(px(32.))
                                            .rounded(px(2.))
                                            .bg(ui::tokens::border()),
                                    ),
                            )
                        },
                    )
                    .when(inspector_open, |d| {
                        let anim_seq = self.workbench_ui.inspector_anim_seq;
                        d.child(
                            if view_mode == FlowViewMode::Graph && !compact && !stacked_graph {
                                ui::slide_panel("wb-flow-inspector", true, anim_seq, inspector_pane)
                            } else {
                                inspector_pane.into_any_element()
                            },
                        )
                    }),
            )
            .child({
                let has_unsaved = self.workbench_has_unsaved_draft(cx);
                let footer_summary = if has_unsaved {
                    format!(
                        "未保存草稿 · {} 个步骤 · {} 条接口连线",
                        flow.steps.len(),
                        flow.edges.len()
                    )
                } else {
                    format!(
                        "{} 个步骤 · {} 条接口连线",
                        flow.steps.len(),
                        flow.edges.len()
                    )
                };
                div()
                    .flex_none()
                    .children(ui::layout_probe("workbench-editor-footer"))
                    .child(ui::dialog_footer(
                        Some(footer_summary),
                        vec![
                            ui::button(
                                "workbench-editor-cancel",
                                if has_unsaved {
                                    "放弃草稿"
                                } else {
                                    "返回"
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workbench_return_home(cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                            ui::icon_button("wb-editor-preview", "play", "预览并运行流程")
                                .size(px(ui::metrics::PRIMARY_H))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    match this.stage_editor(cx) {
                                        Ok(id) => this.workbench_prepare_run(&id, window, cx),
                                        Err(error) => this.show_toast(
                                            &format!("无法预览：{error:#}"),
                                            true,
                                            cx,
                                        ),
                                    }
                                }))
                                .into_any_element(),
                            ui::primary_button_state(
                                "workbench-editor-save",
                                "save",
                                "保存流程",
                                has_unsaved,
                            )
                            .when(has_unsaved, |d| {
                                d.on_click(cx.listener(|this, _, _, cx| {
                                    if let Err(error) = this.stage_editor(cx) {
                                        this.show_toast(
                                            &format!("流程未保存：{error:#}"),
                                            true,
                                            cx,
                                        );
                                    } else if this.workbench_commit_draft(cx) {
                                        this.workbench_return_home(cx);
                                        cx.notify();
                                    }
                                }))
                            })
                            .into_any_element(),
                        ],
                    ))
            })
            .children(self.flowchart_drag_overlay(cx))
            .into_any_element()
    }

    fn render_flow_identity(
        &self,
        flow: &Workflow,
        view_mode: FlowViewMode,
        cx: &mut Context<Self>,
    ) -> Div {
        fn measured(name: &'static str, control: impl IntoElement) -> Div {
            div()
                .w_full()
                .min_w_0()
                .child(control)
                .children(ui::layout_probe(name))
        }
        // Keep field labels aligned even when a long name wraps or a hint appears.
        // Wrap the two groups together instead of stranding the last toolbar button.
        let available = self.workspace_width
            - if self.workbench_chat_open && self.workspace_width >= 1060. {
                self.workbench_ui.chat_drawer_width + 8.
            } else {
                0.
            };
        let two_rows = available < 860.;
        let tight = available < 560.;
        let policy = flow.work_file_policy();
        let flow_id = flow.id.clone();
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(ui::tokens::border())
            .children(ui::layout_probe("flow-properties"))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .min_w_0()
                    .when(two_rows, |row| row.w_full().flex_none())
                    .when(!two_rows, |row| row.flex_1().min_w(px(306.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("流程名称").children(ui::layout_probe("flow-label-name")))
                            .child(validation_field(
                                measured(
                                    "flow-field-name",
                                    ui::form_input(&self.workbench_name_input).w_full(),
                                ),
                                self.workbench_name_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .is_empty()
                                    .then(|| "请输入名称".into()),
                            )),
                    )
                    .child(
                        div()
                            .w(px(68.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                label("并行线程数")
                                    .children(ui::layout_probe("flow-label-threads")),
                            )
                            .child(validation_field(
                                measured(
                                    "flow-field-threads",
                                    ui::form_input(&self.workbench_parallelism_input).w_full(),
                                ),
                                (!self
                                    .workbench_parallelism_input
                                    .read(cx)
                                    .value()
                                    .parse::<usize>()
                                    .is_ok_and(|value| (1..=64).contains(&value)))
                                .then(|| "应为 1–64".into()),
                            )),
                    )
                    .child(
                        div()
                            .w(px(90.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                label("流程版本").children(ui::layout_probe("flow-label-version")),
                            )
                            .child(measured(
                                "flow-field-version",
                                ui::form_input(&self.workbench_ui.flow_version_input).w_full(),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(if tight { 6. } else { 8. }))
                    .when(two_rows, |row| row.w_full().flex_none())
                    .when(!two_rows, |row| row.flex_none())
                    .child(
                        div()
                            .w(px(if tight { 128. } else { 132. }))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                label("对象来源").children(ui::layout_probe("flow-label-source")),
                            )
                            .child(measured(
                                "flow-field-source",
                                ui::SelectButton::new("workbench-flow-files", policy.label())
                                    .w_full()
                                    .popup_menu(move |mut menu, _, _| {
                                        for choice in WorkFilePolicy::ALL {
                                            menu = menu.menu_with_check(
                                                choice.label(),
                                                choice == policy,
                                                Box::new(WorkbenchSetFilePolicy {
                                                    flow_id: flow_id.clone(),
                                                    policy: choice,
                                                }),
                                            );
                                        }
                                        menu
                                    }),
                            )),
                    )
                    .child({
                        let trigger = self.workbench_triggers.get(&flow.id);
                        let trigger_label = trigger
                            .summary_badge()
                            .unwrap_or_else(|| "仅手动运行".to_owned());
                        let trigger_flow_id = flow.id.clone();
                        let eligibility_err = trigger
                            .is_active()
                            .then(|| {
                                let actions = self.workbench_action_revisions();
                                super::triggers::check_auto_trigger_eligibility(flow, &actions)
                                    .err()
                            })
                            .flatten();
                        let last_run_hint = (trigger.is_active() && trigger.last_triggered_at > 0)
                            .then(|| {
                                chrono::DateTime::from_timestamp(
                                    trigger.last_triggered_at as i64,
                                    0,
                                )
                                .map(|d| {
                                    format!(
                                        "上次触发：{}",
                                        d.with_timezone(&chrono::Local).format("%m/%d %H:%M")
                                    )
                                })
                            })
                            .flatten();
                        div()
                            .when(two_rows, |field| field.flex_1().min_w(px(120.)))
                            .when(!two_rows, |field| field.flex_none().w(px(148.)))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                label("自动触发").children(ui::layout_probe("flow-label-trigger")),
                            )
                            .child(measured(
                                "flow-field-trigger",
                                ui::SelectButton::new("workbench-flow-trigger", trigger_label)
                                    .w_full()
                                    .selected(trigger.is_active())
                                    .popup_menu(move |menu, _, _| {
                                        menu.menu_with_check(
                                            "监视目录新增音频自动运行",
                                            trigger.on_folder_change,
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ToggleFolderWatch,
                                            }),
                                        )
                                        .separator()
                                        .menu_with_check(
                                            "关闭定时调度",
                                            !trigger.schedule_enabled,
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleOff,
                                            }),
                                        )
                                        .menu_with_check(
                                            "每 15 分钟自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.is_none()
                                                && trigger.schedule_interval_minutes == 15,
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleInterval(
                                                    15,
                                                ),
                                            }),
                                        )
                                        .menu_with_check(
                                            "每 1 小时自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.is_none()
                                                && trigger.schedule_interval_minutes == 60,
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleInterval(
                                                    60,
                                                ),
                                            }),
                                        )
                                        .menu_with_check(
                                            "每 6 小时自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.is_none()
                                                && trigger.schedule_interval_minutes == 360,
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleInterval(
                                                    360,
                                                ),
                                            }),
                                        )
                                        .menu_with_check(
                                            "每天 03:00 自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.as_deref()
                                                    == Some("03:00"),
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleDaily(
                                                    "03:00".into(),
                                                ),
                                            }),
                                        )
                                        .menu_with_check(
                                            "每天 08:00 自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.as_deref()
                                                    == Some("08:00"),
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleDaily(
                                                    "08:00".into(),
                                                ),
                                            }),
                                        )
                                        .menu_with_check(
                                            "每天 21:00 自动运行",
                                            trigger.schedule_enabled
                                                && trigger.schedule_daily_time.as_deref()
                                                    == Some("21:00"),
                                            Box::new(WorkbenchSetTrigger {
                                                flow_id: trigger_flow_id.clone(),
                                                action: WorkbenchTriggerAction::ScheduleDaily(
                                                    "21:00".into(),
                                                ),
                                            }),
                                        )
                                    }),
                            ))
                            .when_some(eligibility_err, |col, reason| {
                                col.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ui::tokens::danger())
                                        .child(format!("暂无法自动触发：{reason}")),
                                )
                            })
                            .when_some(last_run_hint, |col, hint| {
                                col.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ui::tokens::text_tertiary())
                                        .child(hint),
                                )
                            })
                    })
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .mt(px(22.))
                            .gap(px(if tight { 2. } else { 4. }))
                            .children(ui::layout_probe("flow-field-actions"))
                            .child(
                                ui::control_track()
                                    .children(ui::layout_probe("flow-field-mode"))
                                    .children(
                                        [
                                            (FlowViewMode::Graph, "流程图"),
                                            (FlowViewMode::List, "列表"),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(mode, title)| {
                                                ui::track_segment(
                                                    if mode == FlowViewMode::Graph {
                                                        "flow-mode-graph"
                                                    } else {
                                                        "flow-mode-list"
                                                    },
                                                    title,
                                                    view_mode == mode,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.workbench_ui.flow_view_mode = mode;
                                                    this.workbench_ui.wiring_from = None;
                                                    cx.notify();
                                                }))
                                            },
                                        ),
                                    ),
                            )
                            .when(view_mode == FlowViewMode::Graph, |d| {
                                let flow_id = flow.id.clone();
                                let reset_flow_id = flow.id.clone();
                                let inspector_open = self.workbench_ui.flow_inspector_open;
                                d.child(
                                    ui::icon_button(
                                        "flow-auto-wire",
                                        "refresh-cw",
                                        "自动对接兼容接口",
                                    )
                                    .size(px(ui::metrics::CONTROL_H))
                                    .children(ui::layout_probe("flow-field-wire"))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.workbench_auto_wire_flow(&flow_id, window, cx);
                                        },
                                    )),
                                )
                                .child(
                                    ui::icon_button(
                                        "flow-auto-layout",
                                        "layout-grid",
                                        "自动整理节点位置",
                                    )
                                    .size(px(ui::metrics::CONTROL_H))
                                    .children(ui::layout_probe("flow-field-layout"))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.workbench_reset_flow_layout(&reset_flow_id, cx);
                                        },
                                    )),
                                )
                                .child(
                                    ui::icon_button_active(
                                        "flow-toggle-inspector",
                                        "sliders-horizontal",
                                        if inspector_open {
                                            "收起属性面板"
                                        } else {
                                            "展开属性面板"
                                        },
                                        inspector_open,
                                    )
                                    .size(px(ui::metrics::CONTROL_H))
                                    .children(ui::layout_probe("flow-field-inspector"))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.workbench_ui.flow_inspector_open =
                                                !this.workbench_ui.flow_inspector_open;
                                            if this.workbench_ui.flow_inspector_open {
                                                this.workbench_ui.inspector_anim_seq = this
                                                    .workbench_ui
                                                    .inspector_anim_seq
                                                    .wrapping_add(1);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_flowchart_canvas(
        &self,
        flow: &Workflow,
        selected: Option<usize>,
        revisions: &[CustomAction],
        invalid_steps: &std::collections::HashSet<&str>,
        compact: bool,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat_w = if self.workbench_chat_open && self.workspace_width >= 1060. {
            self.workbench_ui.chat_drawer_width + 8.
        } else {
            0.0
        };
        let inspector_w = if stacked || !self.workbench_ui.flow_inspector_open {
            0.0
        } else {
            self.flow_inspector_layout_width(compact) + 8.
        };
        let avail_w = (self.workspace_width - chat_w - inspector_w - 2.).max(220.);
        let data_edges = auto_layout::data_edges(flow);
        let wiring_from = self.workbench_ui.wiring_from.clone();
        let wiring_from_pos = wiring_from.as_ref().and_then(|(step, _)| {
            flow.steps
                .iter()
                .position(|candidate| candidate.id == *step)
        });
        let wiring_from_kind =
            wiring_from
                .as_ref()
                .zip(wiring_from_pos)
                .and_then(|((_, output), index)| {
                    let action = resolve_action(&flow.steps[index], revisions)?;
                    action
                        .outputs
                        .iter()
                        .find(|candidate| candidate.id == *output)
                        .map(|output| (output.kind, output_display_label(action, output)))
                });
        let (content_w, content_h, nodes) = compute_graph_layout(
            flow,
            revisions,
            avail_w,
            GraphPorts {
                edges: &data_edges,
                expanded: &self.workbench_ui.graph_advanced_expanded,
                wiring: wiring_from_pos.zip(wiring_from_kind.as_ref().map(|(kind, _)| *kind)),
            },
        );

        let node_by_step: HashMap<&str, &NodeGeometry> = flow
            .steps
            .iter()
            .zip(nodes.iter())
            .map(|(step, geom)| (step.id.as_str(), geom))
            .collect();

        // Precompute Bezier curves & arrowheads for GPUI canvas
        struct WireCurve {
            from: Point<Pixels>,
            to: Point<Pixels>,
            color: Rgba,
            dashed: bool,
        }
        let mut curves = Vec::new();

        // Sequential execution flow lines (dashed muted lines)
        for pair in nodes.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            curves.push(WireCurve {
                from: point(px(a.x + a.w), px(a.y + 21.0)),
                to: point(px(b.x), px(b.y + 21.0)),
                color: if selected == Some(a.step_index) || selected == Some(b.step_index) {
                    ui::tokens::accent_line()
                } else {
                    ui::tokens::border()
                },
                dashed: true,
            });
        }

        // Explicit data-flow port edges
        for edge in &data_edges {
            let (Some(from_node), Some(to_node)) = (
                node_by_step.get(edge.from_step_id.as_str()),
                node_by_step.get(edge.to_step_id.as_str()),
            ) else {
                continue;
            };
            let Some(out_idx) = from_node
                .outputs
                .iter()
                .position(|(o, _)| o.id == edge.from_output)
            else {
                continue;
            };
            let Some(in_idx) = to_node.inputs.iter().position(|i| i.id == edge.to_input) else {
                continue;
            };
            let compat = action_source::check_port_compatibility(
                from_node.outputs[out_idx].0.kind,
                to_node.inputs[in_idx].kind,
            );
            let highlighted = self.workbench_selected_step.as_deref()
                == Some(edge.from_step_id.as_str())
                || self.workbench_selected_step.as_deref() == Some(edge.to_step_id.as_str());
            let (base_color, _) = compat_badge_colors(compat);
            curves.push(WireCurve {
                from: output_port_anchor(from_node, out_idx),
                to: input_port_anchor(to_node, in_idx),
                color: if highlighted {
                    ui::tokens::accent()
                } else {
                    base_color
                },
                dashed: false,
            });
        }

        let wires_canvas = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                // Lightweight structural grid lines (capped at a handful of quads to keep redraws fast).
                let step = 112.0_f32;
                let cols = (f32::from(bounds.size.width) / step).ceil() as usize;
                let rows = (f32::from(bounds.size.height) / step).ceil() as usize;
                let line_color = ui::tokens::border_soft();
                for c in 1..cols.min(18) {
                    let x = origin.x + px(c as f32 * step);
                    window.paint_quad(fill(
                        Bounds::new(point(x, origin.y), size(px(1.0), bounds.size.height)),
                        line_color,
                    ));
                }
                for r in 1..rows.min(18) {
                    let y = origin.y + px(r as f32 * step);
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x, y), size(bounds.size.width, px(1.0))),
                        line_color,
                    ));
                }

                for wire in &curves {
                    let p0 = point(origin.x + wire.from.x, origin.y + wire.from.y);
                    let p3 = point(origin.x + wire.to.x, origin.y + wire.to.y);
                    let dx = (f32::from(p3.x - p0.x).abs() * 0.5).max(48.0);
                    let p1 = point(p0.x + px(dx), p0.y);
                    let p2 = point(p3.x - px(dx), p3.y);

                    let mut stroke =
                        gpui::PathBuilder::stroke(px(if wire.dashed { 1.5 } else { 2.3 }));
                    if wire.dashed {
                        stroke = stroke.dash_array(&[px(5.0), px(4.0)]);
                    }
                    stroke.move_to(p0);
                    if f32::from(p3.x) >= f32::from(p0.x) + 12.0 {
                        stroke.cubic_bezier_to(p3, p1, p2);
                    } else {
                        // S-curve wrap between horizontal rows or dragged-left downstream nodes
                        let dy = f32::from(p3.y - p0.y);
                        let loop_y = if dy.abs() < 42.0 { 64.0 } else { 0.0 };
                        let mid_y = point(
                            px((f32::from(p0.x) + f32::from(p3.x)) * 0.5),
                            px((f32::from(p0.y) + f32::from(p3.y)) * 0.5 + loop_y),
                        );
                        stroke.cubic_bezier_to(
                            mid_y,
                            point(p0.x + px(54.0), p0.y + px(18.0 + loop_y * 0.4)),
                            point(mid_y.x + px(28.0), mid_y.y),
                        );
                        stroke.cubic_bezier_to(
                            p3,
                            point(mid_y.x - px(28.0), mid_y.y),
                            point(p3.x - px(54.0), p3.y),
                        );
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, wire.color);
                    }

                    // Arrow head pointing into input port
                    let mut arrow = gpui::PathBuilder::fill();
                    arrow.add_polygon(
                        &[
                            p3,
                            point(p3.x - px(7.0), p3.y - px(4.0)),
                            point(p3.x - px(7.0), p3.y + px(4.0)),
                        ],
                        true,
                    );
                    if let Ok(arrow_path) = arrow.build() {
                        window.paint_path(arrow_path, wire.color);
                    }
                }
            },
        )
        .size_full();

        let node_elements: Vec<AnyElement> = flow
            .steps
            .iter()
            .zip(nodes.iter())
            .map(|(step, geom)| {
                let flow_id = flow.id.clone();
                let step_id = step.id.clone();
                let is_selected = self.workbench_selected_step.as_deref() == Some(step_id.as_str());
                let idx = geom.step_index;
                let step_title = revision_label(step, revisions);

                let in_ports = geom.inputs.iter().enumerate().map(|(in_idx, inp)| {
                    let flow_id = flow_id.clone();
                    let to_step_id = step_id.clone();
                    let to_input = inp.id.clone();
                    let bound_edge = data_edges
                        .iter()
                        .find(|e| e.to_step_id == to_step_id && e.to_input == to_input);
                    let compat_banner =
                        match (&wiring_from, wiring_from_kind.as_ref(), wiring_from_pos) {
                            (Some((from_sid, _)), Some((from_kind, _)), Some(from_pos))
                                if from_sid != &to_step_id =>
                            {
                                if from_pos < idx {
                                    Some(action_source::check_port_compatibility(
                                        *from_kind, inp.kind,
                                    ))
                                } else {
                                    Some(PortCompatibility::Incompatible("只能连向下游步骤"))
                                }
                            }
                            _ => None,
                        };
                    let dot_color = if let Some(compat) = compat_banner {
                        compat_badge_colors(compat).0
                    } else if bound_edge.is_some() {
                        ui::tokens::accent()
                    } else {
                        ui::tokens::border()
                    };

                    let port = div()
                        .id(SharedString::from(format!("graph-in-{idx}-{}", inp.id)))
                        .h(px(NODE_PORT_ROW_H))
                        .flex_none()
                        .relative()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .rounded(px(4.))
                        .when_some(compat_banner, |d, compat| {
                            let (_, bg) = compat_badge_colors(compat);
                            d.bg(bg).cursor_pointer()
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener({
                            let flow_id = flow_id.clone();
                            let to_step_id = to_step_id.clone();
                            let to_input = to_input.clone();
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Some((from_sid, from_out)) =
                                    this.workbench_ui.wiring_from.clone()
                                {
                                    this.workbench_connect_edge(
                                        &flow_id,
                                        &from_sid,
                                        &from_out,
                                        &to_step_id,
                                        &to_input,
                                        window,
                                        cx,
                                    );
                                } else if this.workbench_save_parameter(cx) {
                                    this.workbench_select_step(&to_step_id, window, cx);
                                    this.workbench_flow_show_inputs = false;
                                }
                            }
                        }))
                        .child(
                            div()
                                .absolute()
                                .left(px(-11.))
                                .top(px(8.))
                                .size(px(8.))
                                .rounded_full()
                                .bg(dot_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(if bound_edge.is_some() {
                                    ui::tokens::text()
                                } else {
                                    ui::tokens::text_secondary()
                                })
                                .child(inp.label.clone()),
                        )
                        .when(bound_edge.is_some(), |d| {
                            let flow_id = flow_id.clone();
                            let to_step_id = to_step_id.clone();
                            let to_input = to_input.clone();
                            d.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "graph-unwire-{idx}-{}",
                                        inp.id
                                    )))
                                    .px_1()
                                    .rounded(px(3.))
                                    .cursor_pointer()
                                    .text_size(px(10.))
                                    .text_color(ui::tokens::text_tertiary())
                                    .hover(|h| h.text_color(ui::tokens::danger()))
                                    .child("×")
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.workbench_disconnect_edge(
                                            &flow_id,
                                            &to_step_id,
                                            &to_input,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        });
                    if in_idx >= geom.pinned_inputs && ui::animations_enabled() {
                        port.with_animation(
                            SharedString::from(format!("graph-port-expand-{step_id}-{}", inp.id)),
                            Animation::new(std::time::Duration::from_millis(140))
                                .with_easing(ease_out_quint()),
                            |port, delta| port.opacity(delta),
                        )
                        .into_any_element()
                    } else {
                        port.into_any_element()
                    }
                });

                let out_ports =
                    geom.outputs
                        .iter()
                        .enumerate()
                        .map(|(out_idx, (out, out_label))| {
                            let is_wiring_src = wiring_from
                                .as_ref()
                                .is_some_and(|(sid, oid)| sid == &step_id && oid == &out.id);
                            let step_id = step_id.clone();
                            let out_id = out.id.clone();
                            div()
                                .id(SharedString::from(format!("graph-out-{idx}-{out_idx}")))
                                .h(px(NODE_PORT_ROW_H))
                                .flex_none()
                                .relative()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_1()
                                .px_1()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .when(is_wiring_src, |d| d.bg(ui::tokens::accent_soft()))
                                .hover(|h| h.bg(ui::tokens::subtle()))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let target = (step_id.clone(), out_id.clone());
                                    if this.workbench_ui.wiring_from.as_ref() == Some(&target) {
                                        this.workbench_ui.wiring_from = None;
                                    } else {
                                        this.workbench_ui.wiring_from = Some(target);
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_right()
                                        .text_size(px(11.))
                                        .text_color(if is_wiring_src {
                                            ui::tokens::accent()
                                        } else {
                                            ui::tokens::text_secondary()
                                        })
                                        .child(out_label.clone()),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .right(px(-11.))
                                        .top(px(8.))
                                        .size(px(8.))
                                        .rounded_full()
                                        .bg(if is_wiring_src {
                                            ui::tokens::accent()
                                        } else {
                                            ui::tokens::success()
                                        }),
                                )
                        });

                let drag_x = geom.x.round() as i32;
                let drag_y = geom.y.round() as i32;
                let dragging_this = self
                    .workbench_ui
                    .node_drag
                    .as_ref()
                    .is_some_and(|d| d.step_id == step_id);
                div()
                    .id(("flow-graph-node", idx))
                    .absolute()
                    .left(px(geom.x))
                    .top(px(geom.y))
                    .w(px(geom.w))
                    .h(px(geom.h))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::raised())
                    .border_1()
                    .border_color(if invalid_steps.contains(step_id.as_str()) {
                        ui::tokens::danger()
                    } else if is_selected || dragging_this {
                        ui::tokens::accent()
                    } else {
                        ui::tokens::border()
                    })
                    .shadow_sm()
                    .when(!step.enabled, |d| d.opacity(0.55))
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener({
                        let step_id = step_id.clone();
                        move |this, _, window, cx| {
                            if !this.workbench_save_parameter(cx) {
                                return;
                            }
                            this.workbench_select_step(&step_id, window, cx);
                            this.workbench_flow_show_inputs = false;
                        }
                    }))
                    .child(
                        div()
                            .id(("graph-node-drag", idx))
                            .h(px(NODE_HEADER_H))
                            .flex_none()
                            .px(px(10.))
                            .border_b_1()
                            .border_color(ui::tokens::border_soft())
                            .bg(if is_selected {
                                ui::tokens::accent_soft()
                            } else {
                                ui::tokens::subtle()
                            })
                            .rounded_t(px(ui::metrics::RADIUS_CARD))
                            .cursor(if dragging_this {
                                CursorStyle::ClosedHand
                            } else {
                                CursorStyle::OpenHand
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener({
                                    let flow_id = flow_id.clone();
                                    let step_id = step_id.clone();
                                    move |this, event: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        if this.workbench_save_parameter(cx) {
                                            this.workbench_select_step(&step_id, window, cx);
                                            this.workbench_flow_show_inputs = false;
                                        }
                                        this.workbench_ui.graph_pan = None;
                                        this.workbench_ui.node_drag = Some(super::NodeDragState {
                                            flow_id: flow_id.clone(),
                                            step_id: step_id.clone(),
                                            start_x: f32::from(event.position.x),
                                            start_y: f32::from(event.position.y),
                                            origin_x: drag_x,
                                            origin_y: drag_y,
                                            moved: false,
                                        });
                                        cx.notify();
                                    }
                                }),
                            )
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(20.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(if is_selected {
                                        ui::tokens::accent()
                                    } else {
                                        ui::tokens::raised()
                                    })
                                    .text_color(if is_selected {
                                        ui::tokens::accent_fg()
                                    } else {
                                        ui::tokens::text()
                                    })
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(format!("{}", idx + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::tokens::text())
                                    .child(step_title),
                            )
                            .child(
                                ui::icon_button(
                                    ("graph-node-toggle", idx),
                                    if step.enabled { "check" } else { "x" },
                                    if step.enabled {
                                        "停用步骤"
                                    } else {
                                        "启用步骤"
                                    },
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener({
                                    let flow_id = flow_id.clone();
                                    let step_id = step_id.clone();
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.workbench_toggle_step_enabled(&flow_id, &step_id, cx);
                                    }
                                })),
                            )
                            .child(
                                ui::icon_button(("graph-node-remove", idx), "trash-2", "删除步骤")
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener({
                                        let flow_id = flow_id.clone();
                                        let step_id = step_id.clone();
                                        move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.workbench_remove_step(&flow_id, &step_id, cx);
                                        }
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px(px(6.))
                            .py(px(8.))
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .when(geom.inputs.is_empty() && geom.collapsible == 0, |d| {
                                        d.child(
                                            div()
                                                .h(px(NODE_PORT_ROW_H))
                                                .flex()
                                                .items_center()
                                                .text_size(px(10.))
                                                .text_color(ui::tokens::text_tertiary())
                                                .child("无输入端口"),
                                        )
                                    })
                                    .children(in_ports)
                                    .when(geom.collapsible > 0, |column| {
                                        let step_id = step_id.clone();
                                        column.child(
                                            div()
                                                .id(("graph-advanced", idx))
                                                .h(px(NODE_PORT_ROW_H))
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .px_1()
                                                .text_size(px(11.))
                                                .text_color(ui::tokens::accent())
                                                .cursor_pointer()
                                                .rounded(px(4.))
                                                .hover(|style| style.bg(ui::tokens::subtle()))
                                                .child(if geom.expanded {
                                                    "收起高级端口".into()
                                                } else {
                                                    format!("+ {} 项高级端口", geom.collapsible)
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation()
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let expanded = &mut this
                                                        .workbench_ui
                                                        .graph_advanced_expanded;
                                                    if !expanded.remove(&step_id) {
                                                        expanded.insert(step_id.clone());
                                                    }
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .when(geom.outputs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .h(px(NODE_PORT_ROW_H))
                                                .flex()
                                                .items_center()
                                                .justify_end()
                                                .text_size(px(10.))
                                                .text_color(ui::tokens::text_tertiary())
                                                .child("流程透传"),
                                        )
                                    })
                                    .children(out_ports),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .children(ui::layout_probe("workbench-editor-step-list"))
            .when_some(wiring_from_kind, |d, (kind, out_label)| {
                d.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_1()
                        .bg(ui::tokens::accent_soft())
                        .border_b_1()
                        .border_color(ui::tokens::accent_line())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(ui::tokens::text())
                                .child(format!(
                                    "正在连线：输出「{out_label}」（{}）— 点击下游节点的兼容输入端口即可自动对接",
                                    input_kind_label(kind)
                                )),
                        )
                        .child(
                            ui::icon_button("graph-cancel-wire", "x", "取消当前连线").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.workbench_ui.wiring_from = None;
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(ui::tokens::subtle())
                    .child(
                        div()
                            .id("flow-graph-viewport")
                            .track_scroll(&self.scrollers.workbench_graph)
                            .overflow_scroll()
                            .size_full()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    let offset = this.scrollers.workbench_graph.offset();
                                    this.workbench_ui.node_drag = None;
                                    this.workbench_ui.graph_pan = Some(super::GraphPanState {
                                        start_x: f32::from(event.position.x),
                                        start_y: f32::from(event.position.y),
                                        origin_x: f32::from(offset.x),
                                        origin_y: f32::from(offset.y),
                                    });
                                    cx.notify();
                                }),
                            )
                            .child(if flow.steps.is_empty() {
                                div()
                                    .size_full()
                                    .min_h(px(220.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(ui::empty_state(
                                        "blocks",
                                        "空白流程图",
                                        "点击下方「+」添加节点，拖拽端口连线或自动对接",
                                    ))
                                    .into_any_element()
                            } else {
                                div()
                                    .relative()
                                    .w(px(content_w))
                                    .h(px(content_h))
                                    .child(wires_canvas)
                                    .children(node_elements)
                                    .into_any_element()
                            }),
                    )
                    .child(Scrollbar::new(&self.scrollers.workbench_graph)),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(ui::tokens::border())
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(workbench_add_action_controls(
                                "flow-insert-action",
                                selected,
                                compact,
                                cx,
                            )),
                    )
                    .child(
                        div().min_w_0().flex_1().overflow_hidden().child(ui::overflow_text(
                            "flow-graph-hint",
                            if compact { "拖动节点标题移动，点绿点连线" } else { "拖动标题移动节点，拖动画布平移，点击绿色输出点连线" },
                            12., FontWeight::NORMAL, crate::workspace::muted(), None, true,
                        ))
                    ),
            )
            .into_any_element()
    }

    fn render_flow_step(
        &self,
        flow: &Workflow,
        step: &WorkflowStep,
        index: usize,
        revisions: &[CustomAction],
        invalid: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step_id = step.id.clone();
        let flow_id = flow.id.clone();
        let selected = self.workbench_selected_step.as_deref() == Some(step_id.as_str());
        let param_summary = if step.parameters.is_empty() {
            "使用默认参数".to_string()
        } else {
            step.parameters
                .iter()
                .take(2)
                .map(|(k, v)| {
                    let val = if let Some(s) = v.as_str() {
                        s.to_string()
                    } else if let Some(b) = draft::runtime_binding(v) {
                        format!("运行输入:{b}")
                    } else if let Some((_, out)) = draft::step_output_binding(v) {
                        format!("上游:{out}")
                    } else {
                        v.to_string()
                    };
                    format!("{k}={val}")
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        div()
            .id(("flow-step-row", index))
            .w_full()
            .flex_none()
            .min_h(px(56.))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .border_1()
            .border_color(if invalid {
                ui::tokens::danger()
            } else if selected {
                ui::tokens::accent_line()
            } else {
                ui::tokens::border()
            })
            .bg(if selected {
                ui::tokens::accent_soft()
            } else {
                ui::tokens::card()
            })
            .when(!step.enabled, |d| d.opacity(0.55))
            .cursor(CursorStyle::OpenHand)
            .child(ui::icon("grip", 13., ui::tokens::text_tertiary()))
            .child(
                div()
                    .size(px(22.))
                    .flex_none()
                    .rounded_full()
                    .bg(if selected {
                        ui::tokens::accent()
                    } else {
                        ui::tokens::subtle()
                    })
                    .text_color(if selected {
                        ui::tokens::accent_fg()
                    } else {
                        ui::tokens::text_secondary()
                    })
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(format!("{}", index + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui::tokens::text())
                            .text_ellipsis()
                            .child(revision_label(step, revisions)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(ui::tokens::text_secondary())
                            .text_ellipsis()
                            .child(param_summary),
                    ),
            )
            .on_click(cx.listener({
                let step_id = step_id.clone();
                move |this, _, window, cx| {
                    if !this.workbench_save_parameter(cx) {
                        return;
                    }
                    this.workbench_select_step(&step_id, window, cx);
                    this.workbench_flow_show_inputs = false;
                    cx.notify();
                }
            }))
            .on_drag(
                WorkbenchReorderDrag {
                    kind: WorkbenchReorderKind::Step(flow_id.clone()),
                    id: step_id.clone(),
                },
                |_, _, _, cx| cx.new(|_| WorkbenchDragPreview("移动动作".into())),
            )
            .drag_over::<WorkbenchReorderDrag>(|row, _, _, _| {
                row.border_color(ui::tokens::accent())
            })
            .on_drop(
                cx.listener(move |this, drag: &WorkbenchReorderDrag, _, cx| {
                    if drag.kind == WorkbenchReorderKind::Step(flow_id.clone()) {
                        cx.stop_propagation();
                        this.workbench_reorder_step_at(&flow_id, &drag.id, &step_id, false, cx);
                    }
                }),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_flow_step_detail(
        &self,
        flow: &Workflow,
        step: &WorkflowStep,
        selected: Option<usize>,
        revisions: &[CustomAction],
        in_graph_mode: bool,
        stacked_graph: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = resolve_action(step, revisions);
        let avail_width = if !in_graph_mode {
            (self.workspace_width - if compact { 240. } else { 320. }).max(320.)
        } else if stacked_graph {
            (self.workspace_width - 40.).max(320.)
        } else {
            self.flow_inspector_layout_width(compact) - 24. - ui::metrics::SCROLLBAR_GUTTER
        };

        let mut panel = div()
            .id("flow-step-detail")
            .size_full()
            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(80.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(revision_label(step, revisions)),
                    )
                    .children(
                        [(false, "arrow-up", "前移"), (true, "arrow-down", "后移")]
                            .into_iter()
                            .filter_map(|(down, icon, title)| {
                                let index = selected?;
                                if (down && index + 1 == flow.steps.len()) || (!down && index == 0)
                                {
                                    return None;
                                }
                                let flow_id = flow.id.clone();
                                let step_id = step.id.clone();
                                Some(
                                    ui::icon_button(
                                        ("flow-step-move", usize::from(down)),
                                        icon,
                                        title,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.workbench_move_step(&flow_id, &step_id, down, cx)
                                        },
                                    )),
                                )
                            }),
                    )
                    .child(
                        ui::icon_button("flow-remove-step", "trash-2", "移除步骤").on_click(
                            cx.listener({
                                let flow_id = flow.id.clone();
                                let step_id = step.id.clone();
                                move |this, _, _, cx| {
                                    this.workbench_remove_step(&flow_id, &step_id, cx)
                                }
                            }),
                        ),
                    ),
            );
        if let Some(desc) = action
            .map(|a| a.description.trim())
            .filter(|d| !d.is_empty())
        {
            panel = panel.child(
                div()
                    .text_size(px(12.))
                    .text_color(ui::tokens::text_secondary())
                    .child(desc.to_owned()),
            );
        }
        let supports_step_parallelism = action.is_some_and(|a| {
            !matches!(
                a.implementation,
                super::ActionImplementation::DirectorySnapshot
                    | super::ActionImplementation::ParsePlaylist
                    | super::ActionImplementation::RunProgram
                    | super::ActionImplementation::PowerOperation
            )
        });
        let supports_review = action.is_some_and(super::supports_output_review);
        let outputs_block = action.filter(|a| !a.outputs.is_empty()).map(|a| {
            div()
                .w_full()
                .p_2()
                .rounded(px(ui::metrics::RADIUS_CARD))
                .bg(ui::tokens::subtle())
                .border_1()
                .border_color(ui::tokens::border_soft())
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui::tokens::text_secondary())
                        .child("输出接口（可供下游节点引用）"),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(a.outputs.iter().map(|out| {
                            div()
                                .px_2()
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(ui::tokens::raised())
                                .border_1()
                                .border_color(ui::tokens::border())
                                .text_size(px(11.))
                                .child(format!(
                                    "{}（{}）· {}",
                                    output_display_label(a, out),
                                    out.id,
                                    input_kind_label(out.kind)
                                ))
                        })),
                )
                .into_any_element()
        });
        panel
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(ui::layout_probe("workbench-editor-parameter-fields"))
                    .children(self.render_typed_step_fields(
                        flow,
                        step,
                        selected.unwrap_or(0),
                        revisions,
                        avail_width,
                        supports_review,
                        supports_step_parallelism,
                        cx,
                    ))
                    .when_some(outputs_block, |d, block| d.child(block))
                    .child(label(step_parameter_help(step, revisions))),
            )
            .into_any_element()
    }
}

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct WorkbenchInsertTemplateVariable {
    pub input_id: String,
    pub value: String,
}

type UpstreamOutputGroup = (String, String, Vec<(ActionOutput, String)>);

impl crate::MusicDesk {
    pub(crate) fn workbench_insert_template_variable(
        &mut self,
        event: &WorkbenchInsertTemplateVariable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.workbench_parameter_inputs.get(&event.input_id) {
            field.update(cx, |state, cx| {
                state.replace(event.value.clone(), window, cx)
            });
            cx.notify();
        }
    }

    fn render_flow_input_form(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(label(format!(
                        "运行期输入 · {} 项",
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
                div().w_full().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .id("workbench-flow-inputs-scroll")
                        .flex_1()
                        .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(self.workbench_flow_input_rows.iter().enumerate().map(
                            |(index, input)| {
                                let kind = input.kind;
                                let kinds = [
                                    InputKind::Text,
                                    InputKind::Number,
                                    InputKind::Boolean,
                                    InputKind::Choice,
                                    InputKind::MultiChoice,
                                    InputKind::File,
                                    InputKind::Folder,
                                    InputKind::Json,
                                    InputKind::Arguments,
                                ];
                                div()
                                    .w_full()
                                    .p_2()
                                    .rounded(px(ui::metrics::RADIUS_CARD))
                                    .bg(ui::tokens::card())
                                    .border_1()
                                    .border_color(ui::tokens::border())
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_start()
                                            .gap_2()
                                            .child(
                                                ui::form_input(&input.id).flex_1().min_w(px(90.)),
                                            )
                                            .child(
                                                ui::form_input(&input.label)
                                                    .flex_1()
                                                    .min_w(px(90.)),
                                            )
                                            .child(
                                                ui::SelectButton::new(
                                                    ("workbench-flow-input-kind", index),
                                                    input_kind_label(kind),
                                                )
                                                .w(px(128.))
                                                .popup_menu(move |mut menu, _, _| {
                                                    for candidate in kinds {
                                                        menu = menu.menu_with_check(
                                                            input_kind_label(candidate),
                                                            candidate == kind,
                                                            Box::new(WorkbenchSetFlowInputKind {
                                                                index,
                                                                kind: candidate,
                                                            }),
                                                        );
                                                    }
                                                    menu
                                                }),
                                            )
                                            .child(
                                                ui::check_toggle(
                                                    ("workbench-flow-input-required", index),
                                                    "必填",
                                                    input.required,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.workbench_toggle_flow_input_required(
                                                        index, cx,
                                                    );
                                                })),
                                            )
                                            .child(
                                                ui::check_toggle(
                                                    ("workbench-flow-input-advanced", index),
                                                    "高级项",
                                                    input.advanced,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.workbench_toggle_flow_input_advanced(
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
                                    .when(
                                        matches!(kind, InputKind::Choice | InputKind::MultiChoice),
                                        |d| d.child(ui::form_input(&input.choices).w_full()),
                                    )
                                    .child(label("默认值"))
                                    .child(Self::render_input_default(
                                        input,
                                        InputEditorScope::Flow,
                                        index,
                                        cx,
                                    ))
                                    .child(label("输入提示"))
                                    .child(ui::form_input(&input.placeholder).w_full())
                                    .into_any_element()
                            },
                        )),
                ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_typed_step_fields(
        &self,
        flow: &Workflow,
        step: &WorkflowStep,
        step_index: usize,
        revisions: &[CustomAction],
        available_width: f32,
        supports_review: bool,
        supports_step_parallelism: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let inputs = workflow_action_inputs(step, revisions);
        let mut elements: Vec<AnyElement> = Vec::new();

        // Collect upstream step outputs for edge-binding popup menus
        let upstream_sources: Vec<UpstreamOutputGroup> = flow
            .steps
            .iter()
            .take(step_index)
            .enumerate()
            .filter_map(|(up_idx, up_step)| {
                let act = resolve_action(up_step, revisions)?;
                (!act.outputs.is_empty()).then(|| {
                    (
                        up_step.id.clone(),
                        format!("#{} {}", up_idx + 1, act.name),
                        act.outputs
                            .iter()
                            .map(|o| (o.clone(), output_display_label(act, o)))
                            .collect(),
                    )
                })
            })
            .collect();

        let mut general_indices = Vec::new();
        let mut advanced_indices = Vec::new();
        for (idx, input) in inputs.iter().enumerate() {
            if super::is_advanced_input(input) {
                advanced_indices.push(idx);
            } else {
                general_indices.push(idx);
            }
        }
        let action_usage = resolve_action(step, revisions).map(action_source::script_input_usage);
        let layout = |indices: &[usize], width| {
            action_source::adaptive_layout(
                indices.iter().map(|&index| {
                    let input = &inputs[index];
                    let bound = step.parameters.get(&input.id).is_some_and(|value| {
                        draft::runtime_binding(value).is_some()
                            || draft::step_output_binding(value).is_some()
                    }) || flow
                        .edges
                        .iter()
                        .any(|edge| edge.to_step_id == step.id && edge.to_input == input.id);
                    (
                        input,
                        bound
                            || action_usage
                                .as_ref()
                                .is_some_and(|usage| usage.is_wide(&input.id)),
                    )
                }),
                width,
            )
            .1
        };

        if inputs.is_empty() {
            elements.push(
                div()
                    .p_3()
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::subtle())
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .child(label("此步骤无需额外配置参数。"))
                    .into_any_element(),
            );
        } else if !general_indices.is_empty() {
            elements.extend(action_source::adaptive_rows(
                layout(&general_indices, available_width),
                |index| {
                    let original = general_indices[index];
                    self.render_single_parameter_card(
                        flow,
                        step,
                        &inputs[original],
                        original,
                        &upstream_sources,
                        cx,
                    )
                },
            ));
        }

        let has_advanced_controls =
            !advanced_indices.is_empty() || supports_review || supports_step_parallelism;
        if has_advanced_controls {
            let step_p_val = self
                .workbench_ui
                .step_parallelism_input
                .read(cx)
                .value()
                .trim()
                .to_owned();
            let step_p_err = (supports_step_parallelism
                && !step_p_val.is_empty()
                && !step_p_val
                    .parse::<usize>()
                    .is_ok_and(|value| (1..=64).contains(&value)))
            .then(|| "步骤并行线程数应为 1–64 的整数（留空继承流程设置）".to_owned());

            let mut adv_customized = 0usize;
            let mut adv_has_error = step_p_err.is_some();
            if supports_review && step.review_output {
                adv_customized += 1;
            }
            if supports_step_parallelism && !step_p_val.is_empty() {
                adv_customized += 1;
            }
            for &orig_idx in &advanced_indices {
                let input = &inputs[orig_idx];
                let has_binding = step.parameters.get(&input.id).is_some_and(|v| {
                    draft::runtime_binding(v).is_some() || draft::step_output_binding(v).is_some()
                });
                if has_binding {
                    adv_customized += 1;
                    continue;
                }
                if self.step_field_error(step, input, cx).is_some() {
                    adv_has_error = true;
                    adv_customized += 1;
                    continue;
                }
                let raw = self
                    .workbench_parameter_inputs
                    .get(&input.id)
                    .map(|f| f.read(cx).value().to_string())
                    .unwrap_or_default();
                match super::input_validation::field_value(input, &raw) {
                    Ok(val) => {
                        if super::value_differs_from_default(input, val.as_ref()) {
                            adv_customized += 1;
                        }
                    }
                    Err(_) => {
                        adv_has_error = true;
                        adv_customized += 1;
                    }
                }
            }

            let total_adv = advanced_indices.len()
                + usize::from(supports_review)
                + usize::from(supports_step_parallelism);
            let expanded =
                self.workbench_ui.step_advanced_expanded.contains(&step.id) || adv_has_error;
            let summary = if expanded {
                format!("共 {total_adv} 项 · 点击收起")
            } else {
                format!("共 {total_adv} 项 · 默认值已生效")
            };

            let mut adv_body: Vec<AnyElement> = Vec::new();
            if expanded {
                if supports_review {
                    let flow_id = flow.id.clone();
                    let step_id = step.id.clone();
                    adv_body.push(
                        ui::check_toggle(
                            "flow-step-review-output",
                            "运行后确认输出",
                            step.review_output,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(step) = this
                                .workbench_state
                                .workflows
                                .iter_mut()
                                .find(|flow| flow.id == flow_id)
                                .and_then(|flow| {
                                    flow.steps.iter_mut().find(|step| step.id == step_id)
                                })
                            {
                                step.review_output = !step.review_output;
                            }
                            this.workbench_persist(cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                }
                if supports_step_parallelism {
                    adv_body.push(
                        div()
                            .w_full()
                            .p_2()
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .bg(ui::tokens::subtle())
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("步骤独立并行度"),
                                    )
                                    .child(label(format!(
                                        "留空继承流程并行度（当前默认 {}）",
                                        flow.parallelism
                                    ))),
                            )
                            .child(div().w(px(92.)).flex_none().child(validation_field(
                                ui::form_input(&self.workbench_ui.step_parallelism_input).w_full(),
                                step_p_err,
                            )))
                            .into_any_element(),
                    );
                }
                if !advanced_indices.is_empty() {
                    adv_body.extend(action_source::adaptive_rows(
                        layout(&advanced_indices, available_width - 24.),
                        |index| {
                            let original = advanced_indices[index];
                            self.render_single_parameter_card(
                                flow,
                                step,
                                &inputs[original],
                                original,
                                &upstream_sources,
                                cx,
                            )
                        },
                    ));
                }
                if adv_customized > 0 {
                    let flow_id = flow.id.clone();
                    let step_id = step.id.clone();
                    let reset_defaults: Vec<(String, String)> = advanced_indices
                        .iter()
                        .filter_map(|&orig_idx| {
                            let input = &inputs[orig_idx];
                            let has_binding = step.parameters.get(&input.id).is_some_and(|v| {
                                draft::runtime_binding(v).is_some()
                                    || draft::step_output_binding(v).is_some()
                            });
                            (!has_binding).then(|| {
                                let text = super::action_input_default(input)
                                    .as_ref()
                                    .map(super::value_to_input_text)
                                    .unwrap_or_default();
                                (input.id.clone(), text)
                            })
                        })
                        .collect();
                    adv_body.push(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .child(ui::button("step-advanced-reset", "恢复高级默认").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    if let Some(step) = this
                                        .workbench_state
                                        .workflows
                                        .iter_mut()
                                        .find(|f| f.id == flow_id)
                                        .and_then(|f| f.steps.iter_mut().find(|s| s.id == step_id))
                                    {
                                        step.review_output = false;
                                        step.parallelism = None;
                                    }
                                    this.workbench_ui
                                        .step_parallelism_input
                                        .update(cx, |input, cx| {
                                            input.set_value(String::new(), window, cx)
                                        });
                                    for (id, default_text) in &reset_defaults {
                                        if let Some(field) = this.workbench_parameter_inputs.get(id)
                                        {
                                            let text = default_text.clone();
                                            field.update(cx, |input, cx| {
                                                input.set_value(text, window, cx)
                                            });
                                        }
                                    }
                                    let _ = this.workbench_save_parameter(cx);
                                    this.workbench_persist(cx);
                                    cx.notify();
                                }),
                            ))
                            .into_any_element(),
                    );
                }
            }

            let toggle_step_id = step.id.clone();
            elements.push(
                ui::advanced_section(
                    ui::advanced_toggle_row(
                        SharedString::from(format!("step-adv-toggle-{}", step.id)),
                        "高级配置",
                        summary,
                        adv_customized,
                        adv_has_error,
                        expanded,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this
                            .workbench_ui
                            .step_advanced_expanded
                            .remove(&toggle_step_id)
                        {
                            this.workbench_ui
                                .step_advanced_expanded
                                .insert(toggle_step_id.clone());
                        }
                        cx.notify();
                    })),
                    expanded,
                    adv_body,
                )
                .into_any_element(),
            );
        }

        elements
    }

    fn render_single_parameter_card(
        &self,
        flow: &Workflow,
        step: &WorkflowStep,
        input: &ActionInput,
        input_index: usize,
        upstream_sources: &[UpstreamOutputGroup],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = self.workbench_parameter_inputs.get(&input.id).cloned();
        let runtime_bind = step
            .parameters
            .get(&input.id)
            .and_then(draft::runtime_binding)
            .map(str::to_owned);
        let upstream_bind = step
            .parameters
            .get(&input.id)
            .and_then(draft::step_output_binding)
            .map(|(s, o)| (s.to_owned(), o.to_owned()));

        let compat_outputs: Vec<(String, String, String, String, PortCompatibility)> =
            upstream_sources
                .iter()
                .flat_map(|(sid, sname, outs)| {
                    outs.iter().filter_map(move |(out, olabel)| {
                        let compat = action_source::check_port_compatibility(out.kind, input.kind);
                        compat.is_usable().then(|| {
                            (
                                sid.clone(),
                                sname.clone(),
                                out.id.clone(),
                                olabel.clone(),
                                compat,
                            )
                        })
                    })
                })
                .collect();

        let toggle_runtime = ui::icon_button_active(
            ("step-runtime", input_index),
            "sliders-horizontal",
            if runtime_bind.is_some() {
                "当前为运行时输入 · 点击改用固定值"
            } else {
                "改为运行时由用户填写"
            },
            runtime_bind.is_some(),
        )
        .on_click(cx.listener({
            let input = input.clone();
            let step_id = step.id.clone();
            move |this, _, window, cx| this.toggle_runtime_parameter(&step_id, &input, window, cx)
        }));

        let card_shell = div()
            .id(("step-param-card", input_index))
            .w_full()
            .min_w_0()
            .p_2()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .bg(ui::tokens::card())
            .border_1()
            .border_color(if upstream_bind.is_some() || runtime_bind.is_some() {
                ui::tokens::accent_line()
            } else {
                ui::tokens::border()
            })
            .flex()
            .flex_col()
            .gap(px(6.));

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!(
                                "{}{}",
                                input.label,
                                if input.required { " *" } else { "" }
                            )),
                    )
                    .child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(ui::tokens::subtle())
                            .text_size(px(10.))
                            .text_color(ui::tokens::text_tertiary())
                            .child(input_kind_label(input.kind)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(!compat_outputs.is_empty() && upstream_bind.is_none(), |d| {
                        let flow_id = flow.id.clone();
                        let to_step_id = step.id.clone();
                        let to_input = input.id.clone();
                        let options = compat_outputs.clone();
                        d.child(
                            ui::SelectButton::new(("step-bind-upstream", input_index), "接上游")
                                .compact()
                                .tooltip("接入上游步骤输出接口")
                                .popup_menu(move |mut menu, _, _| {
                                    for (sid, sname, oid, olabel, compat) in &options {
                                        menu = menu.menu_with_check(
                                            format!("{sname} · {olabel}（{}）", compat.label()),
                                            false,
                                            Box::new(WorkbenchBindEdge {
                                                flow_id: flow_id.clone(),
                                                from_step_id: sid.clone(),
                                                from_output: oid.clone(),
                                                to_step_id: to_step_id.clone(),
                                                to_input: to_input.clone(),
                                            }),
                                        );
                                    }
                                    menu
                                }),
                        )
                    })
                    .when(upstream_bind.is_none(), |d| d.child(toggle_runtime)),
            );

        if let Some((from_sid, from_out)) = upstream_bind {
            let source_name = upstream_sources
                .iter()
                .find(|(sid, _, _)| sid == &from_sid)
                .map(|(_, sname, outs)| {
                    let olabel = outs
                        .iter()
                        .find(|(o, _)| o.id == from_out)
                        .map(|(_, l)| l.as_str())
                        .unwrap_or(from_out.as_str());
                    format!("{sname} · {olabel}")
                })
                .unwrap_or_else(|| format!("{from_sid} · {from_out}"));
            let flow_id = flow.id.clone();
            let step_id = step.id.clone();
            let input_id = input.id.clone();
            return card_shell
                .child(header)
                .child(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(ui::tokens::accent_soft())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(ui::tokens::text())
                                .child(format!("已接入：{source_name}")),
                        )
                        .child(
                            ui::icon_button(("step-unwire", input_index), "x", "断开端口连线")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.workbench_disconnect_edge(
                                        &flow_id, &step_id, &input_id, window, cx,
                                    );
                                })),
                        ),
                )
                .into_any_element();
        }

        if let Some(id) = runtime_bind {
            return card_shell
                .child(header)
                .child(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(ui::tokens::accent_soft())
                        .text_size(px(12.))
                        .text_color(ui::tokens::text())
                        .child(format!("运行时由用户填写 · 参数标识 `{id}`")),
                )
                .into_any_element();
        }

        let error = self.step_field_error(step, input, cx);
        card_shell
            .child(header)
            .child(validation_field(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(match input.kind {
                        InputKind::Choice => {
                            let field = field.clone();
                            let current = field
                                .as_ref()
                                .map(|field| field.read(cx).value().to_string())
                                .unwrap_or_default();
                            let button_label = if current.is_empty() {
                                "选择…".to_string()
                            } else {
                                super::choice_options::display_label_for_value(
                                    &input.choices,
                                    &current,
                                )
                            };
                            ui::SelectButton::new(("workbench-choice", input_index), button_label)
                                .flex_1()
                                .min_w(px(140.))
                                .popup_menu({
                                    let options =
                                        super::choice_options::parse_choice_options(&input.choices);
                                    let input_id = input.id.clone();
                                    move |mut menu, _, _| {
                                        for opt in &options {
                                            menu = menu.menu_with_check(
                                                opt.label.clone(),
                                                opt.value == current,
                                                Box::new(WorkbenchSetChoice {
                                                    input_id: input_id.clone(),
                                                    value: opt.value.clone(),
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
                                    super::selected_choices(field.read(cx).value().as_str())
                                })
                                .unwrap_or_default();
                            let options =
                                super::choice_options::parse_choice_options(&input.choices);
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children(options.into_iter().enumerate().map(
                                    |(choice_index, opt)| {
                                        let active = selected.contains(&opt.value);
                                        let mut next = selected.clone();
                                        if active {
                                            next.retain(|value| value != &opt.value);
                                        } else {
                                            next.push(opt.value.clone());
                                        }
                                        let field = field.clone();
                                        ui::filter_chip(
                                            ("workbench-multi", input_index * 100 + choice_index),
                                            opt.label,
                                            active,
                                        )
                                        .on_click(move |_, window, cx| {
                                            if let Some(field) = &field {
                                                field.update(cx, |state, cx| {
                                                    state.set_value(
                                                        serde_json::json!(next).to_string(),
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
                                .flex()
                                .child(
                                    ui::check_toggle(
                                        ("workbench-boolean-check", input_index),
                                        if checked { "已开启" } else { "未开启" },
                                        checked,
                                    )
                                    .on_click(
                                        move |_, window, app| {
                                            if let Some(field) = &field {
                                                field.update(app, |input, cx| {
                                                    input.set_value(
                                                        (!checked).to_string(),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }
                                        },
                                    ),
                                )
                                .into_any_element()
                        }
                        _ => ui::field(
                            field
                                .as_ref()
                                .map(|field| ui::form_input(field).w_full())
                                .unwrap_or_else(|| {
                                    ui::form_input(&self.workbench_parameter_input).w_full()
                                }),
                        )
                        .flex_1()
                        .min_w_0()
                        .into_any_element(),
                    })
                    .when(
                        matches!(input.kind, InputKind::Folder | InputKind::File),
                        |d| {
                            let directory = input.kind == InputKind::Folder;
                            let extensions = input.choices.clone();
                            let field = field.clone();
                            d.child(
                                ui::icon_button(
                                    ("workbench-editor-pick-folder", input_index),
                                    if directory {
                                        "folder-open"
                                    } else {
                                        "file-input"
                                    },
                                    if directory {
                                        "选择目录"
                                    } else {
                                        "选择文件"
                                    },
                                )
                                .on_click(cx.listener(
                                    move |_, _, window, cx| {
                                        if let Some(field) = &field {
                                            Self::workbench_pick_parameter_path_ext(
                                                field.clone(),
                                                directory,
                                                &extensions,
                                                window,
                                                cx,
                                            );
                                        }
                                    },
                                )),
                            )
                        },
                    )
                    .when(
                        matches!(
                            (step.action_id.as_str(), input.id.as_str()),
                            ("musicdesk.rename_file", "pattern")
                                | ("musicdesk.move_file" | "musicdesk.copy_file", "destination")
                        ),
                        |row| {
                            let input_id = input.id.clone();
                            row.child(
                                ui::SelectButton::new(
                                    ("flow-template-variable", input_index),
                                    "变量",
                                )
                                .compact()
                                .tooltip("插入路径/元数据模板变量")
                                .popup_menu(
                                    move |mut menu, _, _| {
                                        for (name, token) in [
                                            ("标题", "title"),
                                            ("艺术家", "artist"),
                                            ("专辑", "album"),
                                            ("专辑艺术家", "album_artist"),
                                            ("曲号", "track"),
                                            ("扩展名", "ext"),
                                            ("原文件名", "filename"),
                                            ("格式", "format"),
                                            ("大小分组", "size_bucket"),
                                            ("时长分组", "duration_bucket"),
                                        ] {
                                            menu = menu.menu_with_check(
                                                format!("{name} · {{{token}}}"),
                                                false,
                                                Box::new(WorkbenchInsertTemplateVariable {
                                                    input_id: input_id.clone(),
                                                    value: format!("{{{token}}}"),
                                                }),
                                            );
                                        }
                                        menu
                                    },
                                ),
                            )
                        },
                    ),
                error,
            ))
            .into_any_element()
    }

    fn flowchart_drag_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.workbench_ui.node_drag.is_none() && self.workbench_ui.graph_pan.is_none() {
            return None;
        }
        Some(
            div()
                .id("flow-canvas-drag-overlay")
                .absolute()
                .inset_0()
                .cursor(CursorStyle::ClosedHand)
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.workbench_ui.node_drag = None;
                        this.workbench_ui.graph_pan = None;
                        cx.notify();
                        return;
                    }
                    if let Some(mut drag) = this.workbench_ui.node_drag.clone() {
                        let dx = f32::from(event.position.x) - drag.start_x;
                        let dy = f32::from(event.position.y) - drag.start_y;
                        if !drag.moved && (dx.abs() >= 2.0 || dy.abs() >= 2.0) {
                            drag.moved = true;
                        }
                        if drag.moved
                            && let Some(flow) = this
                                .workbench_state
                                .workflows
                                .iter_mut()
                                .find(|f| f.id == drag.flow_id)
                            && let Some(step) = flow.steps.iter_mut().find(|s| s.id == drag.step_id)
                        {
                            step.x = Some((drag.origin_x + dx.round() as i32).max(16));
                            step.y = Some((drag.origin_y + dy.round() as i32).max(16));
                        }
                        this.workbench_ui.node_drag = Some(drag);
                        cx.notify();
                    } else if let Some(pan) = this.workbench_ui.graph_pan.clone() {
                        let dx = f32::from(event.position.x) - pan.start_x;
                        let dy = f32::from(event.position.y) - pan.start_y;
                        let max_off = this.scrollers.workbench_graph.max_offset();
                        let max_x = f32::from(max_off.x).max(0.0);
                        let max_y = f32::from(max_off.y).max(0.0);
                        let next_x = (pan.origin_x + dx).clamp(-max_x, 0.0);
                        let next_y = (pan.origin_y + dy).clamp(-max_y, 0.0);
                        this.scrollers
                            .workbench_graph
                            .set_offset(point(px(next_x), px(next_y)));
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workbench_ui.node_drag = None;
                        this.workbench_ui.graph_pan = None;
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workbench_ui.node_drag = None;
                        this.workbench_ui.graph_pan = None;
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn workbench_reset_flow_layout(&mut self, flow_id: &str, cx: &mut Context<Self>) {
        if let Some(flow) = self
            .workbench_state
            .workflows
            .iter_mut()
            .find(|f| f.id == flow_id)
        {
            for step in &mut flow.steps {
                step.x = None;
                step.y = None;
            }
            self.workbench_ui.graph_pan = None;
            self.workbench_ui.node_drag = None;
            self.scrollers
                .workbench_graph
                .set_offset(point(px(0.), px(0.)));
            self.workbench_persist(cx);
            self.show_toast("已自动整理流程图节点位置", false, cx);
            cx.notify();
        }
    }

    pub(super) fn render_action_picker_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(picker) = self.workbench_ui.action_picker.clone() else {
            return div().into_any_element();
        };
        let query = self
            .workbench_ui
            .action_picker_query
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let all_groups = self.workbench_action_groups();
        let any_scope =
            picker.search_name || picker.search_id || picker.search_desc || picker.search_source;
        let candidates: Vec<CustomAction> = self
            .workbench_action_library_items()
            .into_iter()
            .filter(|action| {
                if let Some(target_grp) = picker.group_filter.as_deref()
                    && action.group.trim() != target_grp
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let check_name = picker.search_name || !any_scope;
                let mut matched = false;
                if check_name && action.name.to_lowercase().contains(&query) {
                    matched = true;
                }
                if !matched && picker.search_id && action.id.to_lowercase().contains(&query) {
                    matched = true;
                }
                if !matched
                    && picker.search_desc
                    && action.description.to_lowercase().contains(&query)
                {
                    matched = true;
                }
                if !matched && picker.search_source {
                    let src = action_source::render_action_source(action).to_lowercase();
                    if src.contains(&query) {
                        matched = true;
                    }
                }
                matched
            })
            .collect();

        let total_actions = self.workbench_action_library_items().len();
        let placement_hint = match picker.insert_at {
            Some(pos) => format!("将插入到第 {} 步位置", pos + 1),
            None => "将添加到流程末尾".to_string(),
        };
        let insert_at = picker.insert_at;
        let count = candidates.len();

        let scope_checks = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::tokens::text_secondary())
                    .mr(px(2.))
                    .child("搜索范围"),
            )
            .child(
                ui::filter_chip("picker-scope-name", "名称", picker.search_name).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = this.workbench_ui.action_picker.as_mut() {
                            p.search_name = !p.search_name;
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                ui::filter_chip("picker-scope-id", "标识", picker.search_id).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(p) = this.workbench_ui.action_picker.as_mut() {
                            p.search_id = !p.search_id;
                            cx.notify();
                        }
                    },
                )),
            )
            .child(
                ui::filter_chip("picker-scope-desc", "简介", picker.search_desc).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = this.workbench_ui.action_picker.as_mut() {
                            p.search_desc = !p.search_desc;
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                ui::filter_chip("picker-scope-source", "源代码", picker.search_source).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = this.workbench_ui.action_picker.as_mut() {
                            p.search_source = !p.search_source;
                            cx.notify();
                        }
                    }),
                ),
            );

        ui::modal_scrim("flow-action-picker-overlay")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.workbench_ui.action_picker = None;
                    cx.notify();
                }),
            )
            .child(ui::dialog_entrance(
                "flow-action-picker-anim",
                ui::dialog_panel()
                    .w_full()
                    .max_w(px(780.))
                    .h(px((self.workspace_height - 48.).clamp(360., 580.)))
                    .max_h(px(640.))
                    .children(ui::layout_probe("action-picker-panel"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(ui::dialog_header(
                        "添加动作到流程",
                        Some(placement_hint),
                        Some(
                            ui::icon_button("flow-picker-close", "x", "关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_ui.action_picker = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ).relative().children(ui::layout_probe("action-picker-panel-header")))
                    .child(
                        div()
                            .flex_none()
                            .px(px(20.))
                            .py(px(12.))
                            .bg(ui::tokens::subtle())
                            .border_b_1()
                            .border_color(ui::tokens::border_soft())
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div().flex_1().min_w(px(220.)).child(
                                            ui::form_input(&self.workbench_ui.action_picker_query)
                                                .w_full()
                                                .prefix(ui::icon(
                                                    "search",
                                                    14.,
                                                    ui::tokens::text_tertiary(),
                                                )),
                                        ),
                                    )
                                    .child(scope_checks),
                            )
                            .when(!all_groups.is_empty(), |d| {
                                let cur_grp = picker.group_filter.clone();
                                d.child(
                                    div()
                                        .id("picker-groups")
                                        .w_full()
                                        .min_w_0()
                                        .max_h(px(76.))
                                        .overflow_x_hidden()
                                        .overflow_y_scrollbar()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(ui::tokens::text_secondary())
                                                .mr(px(2.))
                                                .child("分组筛选"),
                                        )
                                        .child(
                                            ui::choice_chip(
                                                "picker-grp-all",
                                                "全部",
                                                cur_grp.is_none(),
                                            )
                                            .on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    if let Some(p) =
                                                        this.workbench_ui.action_picker.as_mut()
                                                    {
                                                        p.group_filter = None;
                                                        cx.notify();
                                                    }
                                                },
                                            )),
                                        )
                                        .children(all_groups.iter().enumerate().map(|(gi, g)| {
                                            let active = cur_grp.as_deref() == Some(g.as_str());
                                            let gval = g.clone();
                                            ui::choice_chip(
                                                ("picker-grp", gi),
                                                g.clone(),
                                                active,
                                            )
                                            .max_w_full()
                                            .overflow_hidden()
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    if let Some(p) =
                                                        this.workbench_ui.action_picker.as_mut()
                                                    {
                                                        p.group_filter = Some(gval.clone());
                                                        cx.notify();
                                                    }
                                                },
                                            ))
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .children(ui::layout_probe("action-picker-panel-body"))
                            .child(if candidates.is_empty() {
                                ui::empty_state(
                                    "search",
                                    "没有找到匹配的动作",
                                    "调整搜索范围或切换分组筛选",
                                )
                                .into_any_element()
                            } else {
                                div()
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .pl(px(20.))
                                    .pr(px(20. + ui::metrics::SCROLLBAR_GUTTER))
                                    .py(px(14.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .children(ui::layout_probe("action-picker-panel-content"))
                                    .children(candidates.into_iter().enumerate().map(
                                        |(idx, action)| {
                                            let blocked =
                                                super::action_block_reason(&action).is_some();
                                            let is_builtin =
                                                super::is_builtin_action_id(&action.id);
                                            let action_id = action.id.clone();
                                            let version = action.version.clone();
                                            let status = super::action_execution_status(&action);
                                            let io_summary = format!(
                                                "输入 {} · 输出 {}",
                                                action.inputs.len(),
                                                action.outputs.len()
                                            );
                                            ui::components::card_surface()
                                                .id(("flow-picker-item", idx))
                                                .relative()
                                                .w_full()
                                                .min_w_0()
                                                .children(ui::layout_probe(format!("action-picker-row-{idx}")))
                                                .px(px(14.))
                                                .py(px(11.))
                                                .when(!blocked, |d| {
                                                    d.cursor_pointer()
                                                        .hover(|s| {
                                                            s.bg(ui::tokens::accent_soft())
                                                                .border_color(
                                                                    ui::tokens::accent_line(),
                                                                )
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.workbench_ui.action_picker =
                                                                    None;
                                                                window.dispatch_action(
                                                                    Box::new(
                                                                        super::WorkbenchAddAction {
                                                                            action_id: action_id
                                                                                .clone(),
                                                                            version: version
                                                                                .clone(),
                                                                            insert_at,
                                                                        },
                                                                    ),
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            },
                                                        ))
                                                })
                                                .when(blocked, |d| d.opacity(0.55))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(12.))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(4.))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .items_center()
                                                                .gap(px(6.))
                                                                .child(
                                                                    div()
                                                                        .max_w_full()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .text_size(px(13.5))
                                                                        .line_height(px(19.))
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(
                                                                            ui::tokens::text(),
                                                                        )
                                                                        .child(action.name.clone()),
                                                                )
                                                                .when(
                                                                    !action.group.trim().is_empty(),
                                                                    |row| {
                                                                        row.child(
                                                                            div()
                                                                                .max_w_full()
                                                                                .min_w_0()
                                                                                .truncate()
                                                                                .px(px(7.))
                                                                                .py(px(1.))
                                                                                .rounded(px(6.))
                                                                                .bg(ui::tokens::accent_soft())
                                                                                .border_1()
                                                                                .border_color(ui::tokens::accent_line())
                                                                                .text_size(px(10.5))
                                                                                .font_weight(FontWeight::MEDIUM)
                                                                                .text_color(ui::tokens::accent())
                                                                                .child(action.group.clone()),
                                                                        )
                                                                    },
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px(px(6.))
                                                                        .py(px(1.))
                                                                        .rounded(px(6.))
                                                                        .bg(ui::tokens::raised())
                                                                        .border_1()
                                                                        .border_color(ui::tokens::border_soft())
                                                                        .text_size(px(10.5))
                                                                        .text_color(ui::tokens::text_secondary())
                                                                        .child(if is_builtin {
                                                                            "内置"
                                                                        } else {
                                                                            "自定义 JS"
                                                                        }),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .items_center()
                                                                .gap(px(8.))
                                                                .child(
                                                                    div()
                                                                        .max_w_full()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .text_size(px(11.5))
                                                                        .text_color(
                                                                            ui::tokens::text_tertiary(),
                                                                        )
                                                                        .child(action.id.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.))
                                                                        .text_color(
                                                                            ui::tokens::text_tertiary(),
                                                                        )
                                                                        .child(format!("· {io_summary}")),
                                                                ),
                                                        )
                                                        .when(
                                                            !action.description.trim().is_empty(),
                                                            |d| {
                                                                d.child(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .overflow_hidden()
                                                                        .text_size(px(12.))
                                                                        .line_height(px(17.))
                                                                        .text_color(
                                                                            ui::tokens::text_secondary(),
                                                                        )
                                                                        .child(
                                                                            action
                                                                                .description
                                                                                .clone(),
                                                                        ),
                                                                )
                                                            },
                                                        ),
                                                )
                                                .child(
                                                    div().relative().w(px(112.)).flex_none().flex().justify_end()
                                                        .children(ui::layout_probe(format!("action-picker-tail-{idx}")))
                                                        .child(if blocked {
                                                        ui::components::status_pill(status, ui::template_tokens::Tone::Danger, false)
                                                        } else {
                                                            ui::components::action_hint("plus", "插入")
                                                    }),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .child(ui::dialog_footer(
                        Some(format!(
                            "显示 {count} / 共 {total_actions} 个动作 · 点击卡片插入，Esc 关闭"
                        )),
                        Vec::new(),
                    ).relative().children(ui::layout_probe("action-picker-panel-footer"))),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod graph_tests {
    use super::{GraphPorts, NODE_PORT_ROW_H, compute_graph_layout, input_port_anchor};
    use crate::workbench::{
        InputKind, Workflow, WorkflowEdge, WorkflowStep, builtin_action_definition,
    };
    use std::collections::HashSet;

    #[test]
    fn folded_advanced_ports_keep_bound_and_compatible_anchors() {
        let mut action = builtin_action_definition("musicdesk.rename_file").unwrap();
        action.id = "user.port_fixture".into();
        let mut original = action.inputs[0].clone();
        original.required = false;
        original.advanced = true;
        original.kind = InputKind::Text;
        action.inputs = ["bound", "suggestion", "another"]
            .into_iter()
            .map(|id| {
                let mut input = original.clone();
                input.id = id.into();
                input
            })
            .collect();
        let flow = Workflow {
            steps: ["source", "target"]
                .into_iter()
                .map(|id| WorkflowStep {
                    id: id.into(),
                    action_id: action.id.clone(),
                    ..Default::default()
                })
                .collect(),
            edges: vec![WorkflowEdge {
                from_step_id: "source".into(),
                to_step_id: "target".into(),
                to_input: "bound".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let nodes = |expanded, wiring| {
            compute_graph_layout(
                &flow,
                std::slice::from_ref(&action),
                800.,
                GraphPorts {
                    edges: &flow.edges,
                    expanded,
                    wiring,
                },
            )
            .2
        };
        let collapsed_steps = HashSet::new();
        let expanded_steps = HashSet::from(["target".into()]);
        let compact = nodes(&collapsed_steps, None);
        assert_eq!(compact[1].inputs.len(), 1);
        assert_eq!(compact[1].inputs[0].id, "bound");
        assert_eq!(compact[1].collapsible, 2);
        let expanded = nodes(&expanded_steps, None);
        assert_eq!(expanded[1].inputs.len(), 3);
        assert!(expanded[1].h > compact[1].h);
        assert_eq!(
            f32::from(input_port_anchor(&expanded[1], 1).y - input_port_anchor(&expanded[1], 0).y),
            NODE_PORT_ROW_H
        );
        let wiring = nodes(&collapsed_steps, Some((0, InputKind::Text)));
        assert_eq!(wiring[1].inputs.len(), 3);
    }
}
