use super::input_defaults::InputEditorScope;
use super::{
    ActionFilterMode, CustomAction, InputKind, WorkbenchSetActionInputKind,
    WorkbenchSetActionOutputKind, action_block_reason, action_execution_status, action_source,
    builtin_action_definition, input_kind_label, is_builtin_action_id,
};
use crate::{MusicDesk, ui, workspace::label};
use gpui::{ClipboardItem, prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{input::TextInput, popup_menu::PopupMenuExt};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DesignTab {
    Definition,
    Parameters,
    Implementation,
    Preview,
}

/// Core reusable parameter/port types. Specialized legacy types remain readable
/// in serialized workflows, while UI editors stay clean and reusable.
const ALL_KINDS: [InputKind; 9] = [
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

fn field(title: &str, input: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui::tokens::text_secondary())
                .child(title.to_owned()),
        )
        .child(input)
}

// The definition, input and output rows share a grid even when the source pane is open.
fn three_fields(first: Div, second: Div, last: Div) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_start()
        .gap_3()
        .child(first.flex_1().min_w(px(124.)))
        .child(second.flex_1().min_w(px(124.)))
        .child(last.w(px(132.)))
}

fn badge(text: impl Into<SharedString>, accent: bool, danger: bool) -> Div {
    div()
        .max_w_full()
        .min_w_0()
        .truncate()
        .px_2()
        .py(px(1.))
        .rounded(px(6.))
        .bg(if danger {
            ui::tokens::subtle()
        } else if accent {
            ui::tokens::accent_soft()
        } else {
            ui::tokens::subtle()
        })
        .text_size(px(11.))
        .text_color(if danger {
            ui::tokens::danger()
        } else if accent {
            ui::tokens::accent()
        } else {
            ui::tokens::text_secondary()
        })
        .child(text.into())
}

impl MusicDesk {
    fn render_validation_rules(
        input: &super::ActionInputEditor,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        use super::input_validation::FormatChoice;
        let rules = &input.validation;
        let numeric = input.kind == InputKind::Number;
        let textual = super::input_validation::supports_text_rules(input.kind);
        let error = input
            .to_input(cx)
            .and_then(|input| super::validate_input_definition(&input))
            .err()
            .map(|error| format!("{error:#}"));
        super::validation_field(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .when(numeric || textual, |section| {
                    section.child(label("输入校验")).child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(field(
                                if numeric { "最小值" } else { "最短长度" },
                                ui::form_input(&rules.min).w_full(),
                            )))
                            .child(div().flex_1().min_w_0().child(field(
                                if numeric { "最大值" } else { "最长长度" },
                                ui::form_input(&rules.max).w_full(),
                            ))),
                    )
                })
                .when(numeric, |section| {
                    let integer_only = rules.integer_only;
                    section.child(
                        ui::check_toggle(("rule-integer", index), "仅允许整数", integer_only)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(row) = this.workbench_action_input_rows.get_mut(index) {
                                    row.validation.integer_only = !integer_only;
                                    this.workbench_sync_to_source(window, cx);
                                    cx.notify();
                                }
                            })),
                    )
                })
                .when(textual, |section| {
                    section.child(
                        div().flex().flex_wrap().gap(px(6.)).children(
                            FormatChoice::ALL
                                .into_iter()
                                .enumerate()
                                .map(|(position, format)| {
                                    ui::choice_chip(
                                        ("rule-format", index * 10 + position),
                                        format.label(),
                                        rules.format == format,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            if let Some(row) =
                                                this.workbench_action_input_rows.get_mut(index)
                                            {
                                                row.validation.format = format;
                                                this.workbench_sync_to_source(window, cx);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                }),
                        ),
                    )
                })
                .when(textual && rules.format.needs_pattern(), |section| {
                    section.child(field("格式内容", ui::form_input(&rules.pattern).w_full()))
                })
                .when(numeric || textual, |section| {
                    section.child(field(
                        "自定义报错提示",
                        ui::form_input(&rules.message).w_full(),
                    ))
                }),
            error,
        )
    }

    pub(super) fn render_action_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let content = match self.workbench_action_tab {
            Some(tab) => self.action_designer(tab, cx),
            None => self.action_catalog(cx),
        };
        div()
            .id("workbench-action-library")
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .relative()
            .flex()
            .flex_col()
            .children(ui::layout_probe("workbench-action-library"))
            .child(content)
            .into_any_element()
    }

    fn action_catalog(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self
            .workbench_action_filter
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let mode = self.workbench_ui.action_filter_mode;
        let group_filter = self.workbench_ui.action_group_filter.clone();
        let all_groups = self.workbench_action_groups();
        let actions: Vec<CustomAction> = self
            .workbench_action_library_items()
            .into_iter()
            .filter(|action| {
                let is_builtin = is_builtin_action_id(&action.id);
                let executable = action_block_reason(action).is_none();
                let mode_ok = match mode {
                    ActionFilterMode::All => true,
                    ActionFilterMode::Builtin => is_builtin,
                    ActionFilterMode::Custom => !is_builtin,
                    ActionFilterMode::Executable => executable,
                };
                if !mode_ok {
                    return false;
                }
                if let Some(target_group) = group_filter.as_deref()
                    && action.group.trim() != target_group
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                format!(
                    "{} {} {} {} {}",
                    action.name,
                    action.id,
                    action.group,
                    action.description,
                    action_execution_status(action)
                )
                .to_lowercase()
                .contains(&query)
            })
            .collect();

        let visible_ids: Vec<String> = actions.iter().map(|a| a.id.clone()).collect();
        let selected_count = self.workbench_ui.action_selected_ids.len();

        let mut rows = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .pl(px(ui::metrics::GUTTER))
            .pr(px(ui::metrics::GUTTER + ui::metrics::SCROLLBAR_GUTTER))
            .py_2()
            .children(ui::layout_probe("workbench-action-list"));

        for (index, action) in actions.iter().enumerate() {
            let id = action.id.clone();
            let id_click = id.clone();
            let id_right = id.clone();
            let id_edit = id.clone();
            let is_builtin = builtin_action_definition(&id).is_some();
            let owner_pkg = crate::packages::owner_of_action(&id);
            let status_text = action_execution_status(action);
            let executable = action_block_reason(action).is_none();
            let selected = self.workbench_ui.action_selected_ids.contains(&id);
            let ids_for_shift = visible_ids.clone();
            let io_summary = format!(
                "输入 {} · 输出 {}",
                action.inputs.len(),
                action.outputs.len()
            );

            rows = rows.child(
                div()
                    .id(("catalog-entry", index))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(if selected {
                        ui::tokens::accent_soft()
                    } else {
                        ui::tokens::card()
                    })
                    .border_1()
                    .border_color(if selected {
                        ui::tokens::accent_line()
                    } else {
                        ui::tokens::border_soft()
                    })
                    .cursor_pointer()
                    .hover(|row| {
                        if selected {
                            row
                        } else {
                            row.bg(ui::tokens::subtle())
                        }
                    })
                    .child(
                        div()
                            .size(px(34.))
                            .flex_none()
                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                            .bg(if selected {
                                ui::tokens::accent()
                            } else {
                                ui::tokens::subtle()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon(
                                if is_builtin { "blocks" } else { "pencil" },
                                16.,
                                if selected {
                                    ui::tokens::accent_fg()
                                } else {
                                    ui::tokens::text_secondary()
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .max_w_full()
                                            .truncate()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ui::tokens::text())
                                            .child(action.name.clone()),
                                    )
                                    .child(badge(
                                        if is_builtin { "内置" } else { "自定义" },
                                        false,
                                        false,
                                    ))
                                    .when(!action.group.trim().is_empty(), |row| {
                                        row.child(badge(action.group.clone(), true, false))
                                    })
                                    .when_some(owner_pkg, |row, (pkg_id, pkg_name)| {
                                        row.child(
                                            div()
                                                .id(("action-owner", index))
                                                .flex_none()
                                                .max_w_full()
                                                .truncate()
                                                .px(px(6.))
                                                .py(px(1.))
                                                .rounded(px(99.))
                                                .bg(ui::tokens::accent_soft())
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(ui::tokens::accent())
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation()
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_package_by_id(
                                                            &pkg_id, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(format!("来自：{pkg_name}")),
                                        )
                                    })
                                    .child(badge(status_text, executable, !executable))
                                    .child(badge(io_summary, false, false))
                                    .child(badge(format!("v{}", action.version), false, false)),
                            )
                            .child(
                                label(if action.description.is_empty() {
                                    action.id.clone()
                                } else {
                                    format!("{} · {}", action.id, action.description)
                                })
                                .w_full()
                                .truncate(),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                ui::icon_button(("catalog-edit", index), "pencil", "编辑动作")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.workbench_ui.action_context_menu = None;
                                        this.workbench_select_action(&id_edit, window, cx);
                                    })),
                            ),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.workbench_ui.action_context_menu = None;
                        if event.click_count() >= 2 {
                            this.workbench_select_action(&id_click, window, cx);
                            return;
                        }
                        if event.modifiers().shift {
                            if let Some(anchor) = this.workbench_ui.action_selection_anchor.clone()
                                && let (Some(a), Some(b)) = (
                                    ids_for_shift.iter().position(|x| x == &anchor),
                                    ids_for_shift.iter().position(|x| x == &id_click),
                                )
                            {
                                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                                if !event.modifiers().control && !event.modifiers().platform {
                                    this.workbench_ui.action_selected_ids.clear();
                                }
                                for item in &ids_for_shift[lo..=hi] {
                                    this.workbench_ui.action_selected_ids.insert(item.clone());
                                }
                            } else {
                                this.workbench_ui
                                    .action_selected_ids
                                    .insert(id_click.clone());
                                this.workbench_ui.action_selection_anchor = Some(id_click.clone());
                            }
                        } else if event.modifiers().control || event.modifiers().platform {
                            if !this.workbench_ui.action_selected_ids.remove(&id_click) {
                                this.workbench_ui
                                    .action_selected_ids
                                    .insert(id_click.clone());
                            }
                            this.workbench_ui.action_selection_anchor = Some(id_click.clone());
                        } else {
                            this.workbench_ui.action_selected_ids.clear();
                            this.workbench_ui
                                .action_selected_ids
                                .insert(id_click.clone());
                            this.workbench_ui.action_selection_anchor = Some(id_click.clone());
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if !this.workbench_ui.action_selected_ids.contains(&id_right) {
                                this.workbench_ui.action_selected_ids.clear();
                                this.workbench_ui
                                    .action_selected_ids
                                    .insert(id_right.clone());
                            }
                            this.workbench_ui.action_context_menu =
                                Some((id_right.clone(), event.position));
                            cx.notify();
                        }),
                    ),
            );
        }

        if actions.is_empty() {
            rows = rows.child(ui::empty_state(
                "blocks",
                "没有匹配的动作",
                "调整搜索或筛选条件，或点击右上角新建动作",
            ));
        }

        let filter_open = self.workbench_ui.action_filter_open;
        let mode_label = match mode {
            ActionFilterMode::All => "全部",
            ActionFilterMode::Builtin => "内置",
            ActionFilterMode::Custom => "自定义",
            ActionFilterMode::Executable => "可用",
        };
        let filter_trigger_label = match group_filter.as_deref() {
            None if mode == ActionFilterMode::All => "筛选".to_string(),
            None => format!("筛选：{mode_label}"),
            Some("") => format!("筛选：{mode_label} · 未分组"),
            Some(g) => format!("筛选：{mode_label} · {g}"),
        };

        let filter_popover = {
            let filter_tabs = [
                (ActionFilterMode::All, "全部"),
                (ActionFilterMode::Builtin, "内置"),
                (ActionFilterMode::Custom, "自定义"),
                (ActionFilterMode::Executable, "可用"),
            ];
            let mut group_chips: Vec<AnyElement> = vec![
                ui::choice_chip("cat-grp-all", "全部分组", group_filter.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workbench_ui.action_group_filter = None;
                        cx.notify();
                    }))
                    .into_any_element(),
                ui::choice_chip(
                    "cat-grp-ungrouped",
                    "未分组",
                    group_filter.as_deref() == Some(""),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.workbench_ui.action_group_filter = Some(String::new());
                    cx.notify();
                }))
                .into_any_element(),
            ];
            for (gi, gname) in all_groups.iter().enumerate() {
                let active = group_filter.as_deref() == Some(gname.as_str());
                let gclone = gname.clone();
                group_chips.push(
                    ui::choice_chip(("cat-grp-item", gi), gname.clone(), active)
                        .max_w_full()
                        .tooltip(ui::components::tooltip_badge(gname.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workbench_ui.action_group_filter = Some(gclone.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            div()
                .relative()
                .flex_none()
                .child(
                    ui::source_filter_trigger(
                        "catalog-filter-btn",
                        filter_trigger_label.clone(),
                        filter_open,
                    )
                    .h(px(ui::metrics::CONTROL_H_SM))
                    .tooltip(ui::components::tooltip_badge(filter_trigger_label))
                    .children(ui::layout_probe("workbench-action-filter"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.workbench_ui.action_filter_open = !filter_open;
                            cx.notify();
                        }),
                    ),
                )
                .when(filter_open, |d| {
                    let panel = ui::components::elevated_surface(div())
                        .id("catalog-filter-floating")
                        .w(px(360.))
                        .max_h(px(310.))
                        .overflow_y_scrollbar()
                        .p_3()
                        .occlude()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.workbench_ui.action_filter_open = false;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(label("类型与状态"))
                                .child(div().flex().flex_wrap().gap(px(6.)).children(
                                    filter_tabs.into_iter().enumerate().map(
                                        |(i, (candidate, label_text))| {
                                            ui::choice_chip(
                                                ("cat-filter", i),
                                                label_text,
                                                mode == candidate,
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.workbench_ui.action_filter_mode =
                                                        candidate;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    ),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(label("按分组筛选"))
                                .child(div().flex().flex_wrap().gap(px(6.)).children(group_chips)),
                        );
                    d.child(ui::filter_popover(
                        Anchor::TopRight,
                        ui::fade_panel("catalog-filter-anim", self.anim.popover_seq, panel),
                    ))
                })
        };

        let mut toolbar = div()
            .px(px(ui::metrics::GUTTER))
            .pb_2()
            .flex_none()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w(px(180.))
                    .children(ui::layout_probe("workbench-action-search"))
                    .child(ui::compact_input(&self.workbench_action_filter).w_full()),
            )
            .child(filter_popover)
            .child(
                ui::icon_button(
                    "catalog-select-all",
                    "list-checks",
                    if selected_count == actions.len() && !actions.is_empty() {
                        "取消全选"
                    } else {
                        "全选当前动作"
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.workbench_ui.action_selected_ids.len() == visible_ids.len()
                        && !visible_ids.is_empty()
                    {
                        this.workbench_ui.action_selected_ids.clear();
                    } else {
                        this.workbench_ui.action_selected_ids =
                            visible_ids.iter().cloned().collect();
                    }
                    cx.notify();
                })),
            );

        if selected_count > 0 {
            let selected_ids: Vec<String> = self
                .workbench_ui
                .action_selected_ids
                .iter()
                .cloned()
                .collect();
            let ids_for_group = selected_ids.clone();
            let has_custom = selected_ids.iter().any(|id| !is_builtin_action_id(id));
            let batch_actions = div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge(format!("已选 {selected_count} 项"), true, false))
                .child(
                    ui::icon_button("catalog-batch-group", "folder", "批量设置分组").on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.workbench_ui
                                .action_group_modal_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            this.workbench_ui.action_group_modal = Some(ids_for_group.clone());
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    ui::icon_button("catalog-batch-export", "file-output", "导出选中动作")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_export_selected_actions(window, cx);
                        })),
                )
                .when(has_custom, |row| {
                    row.child(
                        ui::icon_button("catalog-batch-delete", "trash-2", "删除选中自定义动作")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.workbench_delete_actions(&selected_ids, cx);
                            })),
                    )
                });
            toolbar = toolbar.child(batch_actions);
        }

        let mut root =
            div()
                .id("catalog-root-shell")
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(ui::page_header_parts(
                    vec![
                        ui::icon_button("catalog-close", "arrow-left", "返回工作台")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workbench_ui.action_context_menu = None;
                                this.workbench_return_home(cx);
                            }))
                            .into_any_element(),
                    ],
                    "动作库",
                    Some(format!(
                        "{} 个动作 · 支持筛选、多选与右键批量管理",
                        actions.len()
                    )),
                    vec![
                        ui::icon_button(
                            "catalog-import",
                            "file-input",
                            "导入动作 / 扩展包 (.mdpkg / .mdaction.js / .mdactions.json)",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_import_action(window, cx)
                        }))
                        .into_any_element(),
                        ui::icon_button("catalog-new", "plus", "新建自定义动作")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workbench_new_action(window, cx)
                            }))
                            .into_any_element(),
                    ],
                ))
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(div().size_full().overflow_y_scrollbar().child(rows)),
                )
                .child(ui::status_bar(
                    format!(
                        "动作库 {} 项 · 单击选择 / Ctrl 增减 / Shift 连选 / 双击编辑 / 右键菜单",
                        actions.len()
                    ),
                    Vec::new(),
                ));

        if let Some((menu_id, pos)) = self.workbench_ui.action_context_menu.clone() {
            let is_builtin = is_builtin_action_id(&menu_id);
            let group_targets: Vec<String> = if self.workbench_ui.action_selected_ids.len() > 1
                && self.workbench_ui.action_selected_ids.contains(&menu_id)
            {
                self.workbench_ui
                    .action_selected_ids
                    .iter()
                    .cloned()
                    .collect()
            } else {
                vec![menu_id.clone()]
            };
            let multi_select = group_targets.len() > 1;
            let selected_count = group_targets.len();
            let custom_targets: Vec<String> = group_targets
                .iter()
                .filter(|id| !is_builtin_action_id(id))
                .cloned()
                .collect();
            let builtin_targets: Vec<String> = group_targets
                .iter()
                .filter(|id| is_builtin_action_id(id))
                .cloned()
                .collect();
            let id_edit = menu_id.clone();
            let id_dup = menu_id.clone();
            let id_exp = menu_id.clone();
            let id_del = menu_id.clone();
            let menu_row = |id: &'static str, icon: &'static str, title: String| {
                ui::components::menu_item(id, icon, title, true)
            };
            let mut menu_box = ui::components::context_menu("action-ctx-menu", 240.)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.workbench_ui.action_context_menu = None;
                    cx.notify();
                }));
            if multi_select {
                menu_box = menu_box
                    .child(
                        div()
                            .px(px(13.))
                            .py(px(4.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui::tokens::text_tertiary())
                            .child(format!("已选中 {selected_count} 个动作")),
                    )
                    .child(
                        div()
                            .mx(px(13.))
                            .my(px(4.))
                            .h(px(1.))
                            .bg(ui::tokens::border_soft()),
                    );
            } else {
                menu_box =
                    menu_box
                        .child(menu_row("ctx-edit", "pencil", "编辑动作".into()).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.workbench_ui.action_context_menu = None;
                                this.workbench_select_action(&id_edit, window, cx);
                            }),
                        ))
                        .child(menu_row("ctx-dup", "copy", "复制为新动作".into()).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.workbench_ui.action_context_menu = None;
                                this.workbench_duplicate_action(&id_dup, window, cx);
                            }),
                        ));
            }
            menu_box = menu_box
                .child(
                    menu_row(
                        "ctx-group",
                        "folder",
                        if multi_select {
                            format!("批量设置分组（{selected_count} 个）…")
                        } else {
                            "设置分组…".into()
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workbench_ui.action_context_menu = None;
                        let current_group = if group_targets.len() == 1 {
                            this.workbench_action_library_items()
                                .into_iter()
                                .find(|a| a.id == group_targets[0])
                                .map(|a| a.group)
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        this.workbench_ui
                            .action_group_modal_input
                            .update(cx, |s, cx| s.set_value(current_group, window, cx));
                        this.workbench_ui.action_group_modal = Some(group_targets.clone());
                        cx.notify();
                    })),
                )
                .child(
                    menu_row(
                        "ctx-exp",
                        "file-output",
                        if multi_select {
                            format!("批量导出选中动作（{selected_count} 个）")
                        } else {
                            "导出动作 (.mdaction.js)".into()
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workbench_ui.action_context_menu = None;
                        if !multi_select {
                            this.workbench_ui.action_selected_ids.clear();
                            this.workbench_ui.action_selected_ids.insert(id_exp.clone());
                        }
                        this.workbench_export_selected_actions(window, cx);
                    })),
                )
                .child(
                    div()
                        .mx(px(13.))
                        .my(px(5.))
                        .h(px(1.))
                        .bg(ui::tokens::border_soft()),
                );
            if multi_select {
                if !builtin_targets.is_empty() {
                    let count = builtin_targets.len();
                    menu_box = menu_box.child(
                        menu_row(
                            "ctx-reset-batch",
                            "refresh-cw",
                            format!("批量恢复内置默认（{count} 个）"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workbench_ui.action_context_menu = None;
                            this.workbench_restore_builtin_actions(&builtin_targets, cx);
                        })),
                    );
                }
                if !custom_targets.is_empty() {
                    let count = custom_targets.len();
                    menu_box = menu_box.child(
                        menu_row(
                            "ctx-del-batch",
                            "trash-2",
                            format!("批量删除自定义动作（{count} 个）"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workbench_ui.action_context_menu = None;
                            this.workbench_delete_actions(&custom_targets, cx);
                        })),
                    );
                }
                menu_box = menu_box.child(
                    menu_row("ctx-clear-sel", "x", "取消全部选中".into()).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.workbench_ui.action_context_menu = None;
                            this.workbench_ui.action_selected_ids.clear();
                            this.workbench_ui.action_selection_anchor = None;
                            cx.notify();
                        },
                    )),
                );
            } else if is_builtin {
                menu_box = menu_box.child(
                    menu_row("ctx-reset", "refresh-cw", "恢复出厂默认".into()).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.workbench_ui.action_context_menu = None;
                            this.workbench_action_selected_id = Some(id_del.clone());
                            this.workbench_restore_builtin_action(window, cx);
                        }),
                    ),
                );
            } else {
                menu_box =
                    menu_box.child(menu_row("ctx-del", "trash-2", "删除动作".into()).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.workbench_ui.action_context_menu = None;
                            this.workbench_delete_actions(std::slice::from_ref(&id_del), cx);
                        }),
                    ));
            }
            root = root.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(pos)
                        .snap_to_window_with_margin(px(12.))
                        .child(ui::fade_panel(
                            "action-ctx-menu-anim",
                            self.anim.popover_seq,
                            menu_box,
                        )),
                )
                .with_priority(3),
            );
        }

        if let Some(target_ids) = self.workbench_ui.action_group_modal.clone() {
            root = root.child(self.render_action_group_modal(&target_ids, &all_groups, cx));
        }

        root.into_any_element()
    }

    fn render_action_group_modal(
        &self,
        target_ids: &[String],
        existing_groups: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ids_confirm = target_ids.to_vec();
        let ids_clear = target_ids.to_vec();
        ui::modal_scrim("action-group-modal")
            .child(ui::dialog_entrance(
                "action-group-modal-anim",
                ui::dialog_panel()
                    .w_full()
                    .max_w(px(420.))
                    .child(ui::dialog_header(
                        "设置动作分组",
                        Some(format!("将为 {} 个动作设置分组", target_ids.len())),
                        Some(
                            ui::icon_button("action-group-close", "x", "关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workbench_ui.action_group_modal = None;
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
                            .gap_3()
                            .child(field(
                                "分组名称（可输入新名称）",
                                ui::form_input(&self.workbench_ui.action_group_modal_input)
                                    .w_full(),
                            ))
                            .when(!existing_groups.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("action-group-quick-list")
                                        .max_h(px(184.))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(label("快速选择已有分组"))
                                        .child(
                                            div()
                                                .flex_none()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.))
                                                .children(existing_groups.iter().enumerate().map(
                                                    |(i, g)| {
                                                        let gval = g.clone();
                                                        let active = self
                                                            .workbench_ui
                                                            .action_group_modal_input
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            == g.as_str();
                                                        ui::choice_chip(
                                                            ("pick-existing-grp", i),
                                                            g.clone(),
                                                            active,
                                                        )
                                                        .max_w_full()
                                                        .tooltip(ui::components::tooltip_badge(
                                                            g.clone(),
                                                        ))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.workbench_ui
                                                                    .action_group_modal_input
                                                                    .update(cx, |s, cx| {
                                                                        s.set_value(
                                                                            gval.clone(),
                                                                            window,
                                                                            cx,
                                                                        )
                                                                    });
                                                            },
                                                        ))
                                                    },
                                                )),
                                        ),
                                )
                            }),
                    )
                    .child(ui::dialog_footer(
                        None,
                        vec![
                            ui::button("action-group-clear", "移出分组")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.workbench_set_actions_group(&ids_clear, "", cx);
                                    this.workbench_ui.action_group_modal = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                            ui::primary_button("action-group-save", "check", "保存分组")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let grp = this
                                        .workbench_ui
                                        .action_group_modal_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    this.workbench_set_actions_group(&ids_confirm, &grp, cx);
                                    this.workbench_ui.action_group_modal = None;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }

    fn action_designer(&self, tab: DesignTab, cx: &mut Context<Self>) -> AnyElement {
        let current = self.workbench_action_selected_id.as_ref().and_then(|id| {
            self.workbench_action_library_items()
                .into_iter()
                .find(|action| &action.id == id)
        });
        let split_code = self.workbench_ui.action_source_split;
        let horizontal_split = split_code && self.workspace_width >= 1000.;
        let vertical_split = split_code && !horizontal_split;
        let tabs = if split_code {
            vec![
                (DesignTab::Definition, "基本定义"),
                (DesignTab::Parameters, "输入与输出端口"),
                (DesignTab::Preview, "试填预览"),
            ]
        } else {
            vec![
                (DesignTab::Definition, "基本定义"),
                (DesignTab::Parameters, "输入与输出端口"),
                (DesignTab::Implementation, "源代码与宿主API"),
                (DesignTab::Preview, "试填预览"),
            ]
        };

        let active_tab = if split_code && tab == DesignTab::Implementation {
            DesignTab::Definition
        } else {
            tab
        };

        let left_content = match active_tab {
            DesignTab::Definition => self.designer_definition_panel(current.as_ref(), cx),
            DesignTab::Parameters => self.action_schema_editor(cx),
            DesignTab::Implementation => self.designer_source_panel(cx),
            DesignTab::Preview => self.designer_preview_panel(cx),
        };

        let title = self
            .workbench_action_name_input
            .read(cx)
            .value()
            .to_string();
        let can_reset = current.as_ref().is_some_and(|action| {
            builtin_action_definition(&action.id).is_some()
                && self
                    .workbench_state
                    .custom_actions
                    .iter()
                    .any(|item| item.id == action.id)
        });

        let mut main_area = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .w_full()
            .flex()
            .when(vertical_split, |d| d.flex_col());

        let left_pane = if active_tab == DesignTab::Implementation {
            // Standalone code editor fills 100% of available width & height.
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .p(px(ui::metrics::GUTTER))
                .children(ui::layout_probe("workbench-action-editor"))
                .child(left_content)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .children(ui::layout_probe("workbench-action-editor"))
                .children(ui::layout_probe("workbench-action-scroll"))
                .child(
                    div()
                        .size_full()
                        .overflow_y_scrollbar()
                        .child(ui::fade_panel(
                            "wb-action-tab-content",
                            self.anim.action_tab_seq,
                            div()
                                .w_full()
                                .p(px(ui::metrics::GUTTER))
                                .pr(px(ui::metrics::GUTTER + ui::metrics::SCROLLBAR_GUTTER))
                                .child(left_content),
                        )),
                )
        };
        main_area = main_area.child(left_pane);

        if horizontal_split {
            let max_src = (self.workspace_width - 320.).clamp(300., 760.);
            let src_w = self.workbench_ui.action_source_width.clamp(300., max_src);
            main_area = main_area
                .child(
                    div()
                        .id("wb-action-source-splitter")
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
                                    Some(super::WorkbenchSplitter::ActionSource);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(2.))
                                .h(px(36.))
                                .rounded(px(2.))
                                .bg(ui::tokens::border()),
                        ),
                )
                .child(ui::slide_panel(
                    "wb-action-source-slide",
                    true,
                    self.workbench_ui.action_anim_seq,
                    div()
                        .w(px(src_w))
                        .flex_none()
                        .h_full()
                        .min_h_0()
                        .border_l_1()
                        .border_color(ui::tokens::border())
                        .flex()
                        .flex_col()
                        .p_4()
                        .gap_2()
                        .child(self.designer_source_panel(cx)),
                ));
        } else if vertical_split {
            main_area = main_area.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(ui::tokens::border())
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_2()
                    .child(self.designer_source_panel(cx)),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .child(ui::page_header_parts(
                vec![
                    ui::icon_button("designer-back", "arrow-left", "返回动作库")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_action_tab = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
                if title.is_empty() {
                    "新建动作".to_owned()
                } else {
                    title
                },
                Some("表单与 .mdaction.js 双向同步 · 保存生效".into()),
                vec![
                    ui::icon_button_active(
                        "designer-toggle-split",
                        "sliders-horizontal",
                        if self.workbench_ui.action_source_split {
                            "切换为单栏标签页"
                        } else {
                            "并排显示源码编辑器"
                        },
                        self.workbench_ui.action_source_split,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workbench_ui.action_source_split =
                            !this.workbench_ui.action_source_split;
                        this.workbench_ui.action_anim_seq =
                            this.workbench_ui.action_anim_seq.wrapping_add(1);
                        cx.notify();
                    }))
                    .into_any_element(),
                ],
            ))
            .child(
                div().w_full().px(px(ui::metrics::GUTTER)).pb_2().child(
                    ui::control_track().children(tabs.into_iter().enumerate().map(
                        |(index, (candidate, label_text))| {
                            ui::track_segment(
                                ("design-tab", index),
                                label_text,
                                active_tab == candidate,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.workbench_action_tab = Some(candidate);
                                    cx.notify();
                                },
                            ))
                        },
                    )),
                ),
            )
            .child(main_area)
            .child(
                div()
                    .flex_none()
                    .children(ui::layout_probe("workbench-action-footer"))
                    .flex()
                    .items_center()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .px(px(ui::metrics::GUTTER))
                    .py_2()
                    .border_t_1()
                    .border_color(ui::tokens::border_soft())
                    .child(
                        ui::icon_button(
                            "designer-script-layout",
                            "list-start",
                            "按脚本整理排版：按使用顺序排列参数并整理源码",
                        )
                        .size(px(ui::metrics::CONTROL_H))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_format_action(window, cx)
                        })),
                    )
                    .when(can_reset, |footer| {
                        footer.child(
                            ui::icon_button("designer-reset", "refresh-cw", "恢复出厂默认定义")
                                .size(px(ui::metrics::CONTROL_H))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.workbench_restore_builtin_action(window, cx)
                                })),
                        )
                    })
                    .when(current.is_some(), |footer| {
                        footer.child(
                            ui::icon_button(
                                "designer-export",
                                "file-output",
                                "导出 .mdaction.js 文件",
                            )
                            .size(px(ui::metrics::CONTROL_H))
                            .on_click(cx.listener(
                                |this, _, window, cx| this.workbench_export_action(window, cx),
                            )),
                        )
                    })
                    .child(
                        ui::primary_button("designer-save", "check", "保存动作").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.workbench_save_action(window, cx)
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn designer_definition_panel(
        &self,
        current: Option<&CustomAction>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let existing_groups = self.workbench_action_groups();
        let is_builtin = current
            .as_ref()
            .is_some_and(|a| is_builtin_action_id(&a.id));
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(three_fields(
                field("动作名称", ui::form_input(&self.workbench_action_name_input).w_full()),
                field("动作标识 (ID)", ui::form_input(&self.workbench_ui.action_id_input).w_full()),
                field("版本号", ui::form_input(&self.workbench_ui.action_version_input).w_full()),
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .child(
                        div().flex_1().min_w(px(210.)).child(field(
                            "所属分组（可选）",
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(ui::form_input(&self.workbench_ui.action_group_input).w_full())
                                .when(!existing_groups.is_empty(), |d| {
                                    d.child(div().flex().flex_wrap().gap_1().children(
                                        existing_groups.iter().enumerate().map(|(i, g)| {
                                            let gval = g.clone();
                                            let active_grp =
                                                self.workbench_ui.action_group_input.read(cx).value().trim()
                                                    == g.as_str();
                                            ui::choice_chip(
                                                ("designer-grp-chip", i),
                                                g.clone(),
                                                active_grp,
                                            )
                                            .max_w_full()
                                            .tooltip(ui::components::tooltip_badge(g.clone()))
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                        this.workbench_ui
                                                            .action_group_input
                                                            .update(cx, |s, cx| {
                                                                s.set_value(
                                                                    gval.clone(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            });
                                                    },
                                                ))
                                        }),
                                    ))
                                }),
                        )),
                    )
                    .child(div().flex_1().min_w(px(210.)).child(
                        field(
                            "动作简介",
                            TextInput::new(&self.workbench_ui.action_desc_input)
                                .w_full()
                                .min_h(px(58.)),
                        )
                        .child(label("支持多行自动换行与滚动")),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::card())
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("执行模式"),
                            )
                            .children(current.map(|a| {
                                let status = action_execution_status(a);
                                let executable = action_block_reason(a).is_none();
                                badge(status, executable, !executable)
                            })),
                    )
                    .child(label(if is_builtin {
                        "内置动作：可直接在源代码面板自定义执行脚本，修改后支持底部一键恢复出厂默认。"
                    } else {
                        "脚本动作：统一在沙箱 worker 中执行 async function run(ctx, item, input)，可直接调用所有宿主 API。"
                    })),
            );

        let draft = self.action_from_designer(cx).ok();
        if let Some(action) = draft.as_ref().or(current) {
            body = body.child(self.designer_adaptive_preview_card(action));
        }
        body.into_any_element()
    }

    fn designer_adaptive_preview_card(&self, action: &CustomAction) -> Div {
        let preview_w = if self.workbench_ui.action_source_split && self.workspace_width >= 1000. {
            let max_src = (self.workspace_width - 320.).clamp(300., 760.);
            self.workspace_width - self.workbench_ui.action_source_width.clamp(300., max_src) - 8.
        } else {
            self.workspace_width
        } - (2. * ui::metrics::GUTTER + ui::metrics::SCROLLBAR_GUTTER + 26.);
        let usage = action_source::script_input_usage(action);
        let render_group = |advanced| {
            let inputs: Vec<_> = action
                .inputs
                .iter()
                .filter(|input| super::is_advanced_input(input) == advanced)
                .collect();
            let (_, rows) = action_source::adaptive_layout(
                inputs
                    .iter()
                    .map(|input| (*input, usage.is_wide(&input.id))),
                preview_w - if advanced { 24. } else { 0. },
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .when(!inputs.is_empty(), |group| {
                    group.child(label(if advanced {
                        "高级配置"
                    } else {
                        "一般配置"
                    }))
                })
                .children(action_source::adaptive_rows(rows, |index| {
                    let input = inputs[index];
                    div()
                        .w_full()
                        .min_w_0()
                        .p_2()
                        .rounded(px(ui::metrics::RADIUS_CONTROL))
                        .bg(ui::tokens::card())
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(12.))
                                .child(input.label.clone()),
                        )
                        .child(badge(input_kind_label(input.kind), false, false))
                        .into_any_element()
                }))
        };
        div()
            .w_full()
            .p_3()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .bg(ui::tokens::subtle())
            .border_1()
            .border_color(ui::tokens::border_soft())
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("自适应表单布局预览"),
            )
            .when(action.inputs.is_empty(), |card| {
                card.child(label("此动作没有参数"))
            })
            .child(render_group(false))
            .child(render_group(true))
    }

    fn designer_source_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let editor_ref = self.workbench_ui.action_source_input.read(cx);
        let source_text = editor_ref.value();
        let line_count = editor_ref.line_count();
        let (cur_line, cur_col) = editor_ref.cursor_line_col();
        let char_count = source_text.chars().count();
        let file_id = self
            .workbench_ui
            .action_id_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let file_label = if file_id.is_empty() {
            "untitled.mdaction.js".to_string()
        } else {
            format!("{file_id}.mdaction.js")
        };
        let has_err = self.workbench_ui.action_source_error.is_some();
        let snippets = [
            (
                "+ 查音质版本",
                "\n  const versions = ctx.search.qualities({ platform: 'netease', id: song.id }, { probeSizes: true });",
            ),
            (
                "+ 按大小下载",
                "\n  const dl = ctx.download.song(query, input.output_dir, { quality: 'hires', targetSizeMb: 50, sizeToleranceMb: 10, allowDowngrade: true });",
            ),
            (
                "+ 并发匹配",
                "\n  const matched = ctx.match.autoBatch(files, { scope: 'all', overwrite: 'blank_only', concurrency: 4 });",
            ),
            (
                "+ 音频属性",
                "\n  const info = ctx.library.readAudioInfo(item.path);",
            ),
            (
                "+ 读标签",
                "\n  const tags = ctx.library.readTags(item.path);",
            ),
            (
                "+ 查品质",
                "\n  const q = ctx.library.inspectQuality(item.path);",
            ),
            (
                "+ 比对标签",
                "\n  const diff = ctx.library.compareTags(item.path, { title: item.title, artist: item.artist });",
            ),
            (
                "+ 搜歌词",
                "\n  const lyr = ctx.lyrics.search({ title: item.title, artist: item.artist });",
            ),
            (
                "+ 读 CSV",
                "\n  const table = ctx.fs.readCsv(input.csv_path, { hasHeader: true });",
            ),
            (
                "+ 写 CSV",
                "\n  ctx.fs.writeCsv(input.out_csv, rows, { overwrite: false });",
            ),
            (
                "+ 查重复",
                "\n  const dups = ctx.fs.findDuplicates(input.dir, { mode: 'hash' });",
            ),
            (
                "+ 列目录",
                "\n  const files = ctx.fs.listDir(input.dir, false);",
            ),
            (
                "+ 写 JSON",
                "\n  ctx.fs.writeJson(input.path, { title: item.title });",
            ),
            (
                "+ 解析文件名",
                "\n  const parsed = ctx.utils.parseFilename(item.path);",
            ),
            (
                "+ 正则匹配",
                "\n  const m = ctx.utils.regexMatch(item.stem, '^(?<track>\\\\d+)[.\\\\s-]+(?<title>.+)$');",
            ),
            (
                "+ 查音源",
                "\n  const srcs = ctx.app.listSources('musicUrl');",
            ),
            (
                "+ 查本地曲库",
                "\n  const tracks = ctx.library.searchLibrary(input.query, 20);",
            ),
            ("+ 应用设置", "\n  const cfg = ctx.app.getSettings();"),
            (
                "+ HTTP 请求",
                "\n  const resp = ctx.http.request('POST', input.url, { body: input.body });",
            ),
            (
                "+ 运行程序",
                "\n  const result = ctx.process.run(input.program, input.args, { timeout_seconds: 30 });",
            ),
        ];

        div()
            .w_full()
            .h_full()
            .flex_1()
            .min_h_0()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .border_1()
            .border_color(if has_err {
                ui::tokens::danger()
            } else {
                ui::tokens::border()
            })
            .bg(ui::tokens::raised())
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .bg(ui::tokens::subtle())
                    .border_b_1()
                    .border_color(ui::tokens::border_soft())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                ui::overflow_text(
                                    "wb-source-position",
                                    format!("{file_label} · 行 {cur_line}, 列 {cur_col} · 共 {line_count} 行 · {char_count} 字符 · Ctrl+F 查找"),
                                    12.,
                                    FontWeight::MEDIUM,
                                    ui::tokens::text_secondary(),
                                    None,
                                    true,
                                )
                                .flex_1()
                                .font_family(if cfg!(target_os = "macos") { "Menlo" } else { "Consolas" }),
                            )
                            .child(badge(
                                if has_err { "解析警告" } else { "已双向同步" },
                                !has_err,
                                has_err,
                            ).flex_none()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                ui::icon_button("src-sync-btn", "refresh-cw", "从表单同步到代码")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workbench_sync_to_source(window, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui::icon_button("src-copy-btn", "copy", "复制完整动作源码")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let text = this
                                            .workbench_ui
                                            .action_source_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                                        this.show_toast("已复制动作源码", false, cx);
                                    })),
                            )
                            .child(
                                ui::icon_button_active(
                                    "src-api-toggle",
                                    "info",
                                    if self.workbench_ui.action_show_api_ref {
                                        "隐藏宿主 API 参考"
                                    } else {
                                        "显示宿主 API 参考"
                                    },
                                    self.workbench_ui.action_show_api_ref,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.workbench_ui.action_show_api_ref =
                                            !this.workbench_ui.action_show_api_ref;
                                        this.workbench_ui.action_anim_seq =
                                            this.workbench_ui.action_anim_seq.wrapping_add(1);
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("src-quick-inserts")
                    .w_full()
                    .min_w_0()
                    .min_h(px(34.))
                    .max_h(relative(0.2))
                    .overflow_y_scroll()
                    .flex_none()
                    .px_3()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(ui::tokens::border_soft())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(ui::tokens::text_tertiary())
                            .child("快速插入："),
                    )
                    .children(snippets.into_iter().enumerate().map(|(si, (title, code))| {
                        div()
                            .id(("src-snippet", si))
                            .flex_none()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(ui::tokens::subtle())
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .hover(|s| {
                                s.bg(ui::tokens::accent_soft())
                                    .border_color(ui::tokens::accent_line())
                            })
                            .cursor_pointer()
                            .text_size(px(10.))
                            .text_color(ui::tokens::text_secondary())
                            .child(title)
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                this.workbench_ui
                                    .action_source_input
                                    .update(cx, |s, cx| s.insert_snippet(code, cx));
                                cx.notify();
                            }))
                    })),
            )
            .when(self.workbench_ui.action_show_api_ref, |d| {
                let seq = self.workbench_ui.action_anim_seq;
                d.child(ui::fade_panel(
                    "src-api-ref-panel",
                    seq,
                    div()
                        .w_full()
                        .max_h(px(240.))
                        .p_2()
                        .bg(ui::tokens::subtle())
                        .border_b_1()
                        .border_color(ui::tokens::border_soft())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui::tokens::text())
                                        .child("宿主 API 快速参考（完整示例见 docs/workbench-scripts.md）"),
                                )
                                .child(
                                    ui::icon_button("src-api-copy", "copy", "复制完整 API 参考")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                action_source::HOST_API_DOCS.to_owned(),
                                            ));
                                            this.show_toast("已复制宿主 API 参考", false, cx);
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id("src-api-ref-scroll")
                                .flex_1()
                                .min_h_0()
                                .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                                .overflow_y_scrollbar()
                                .font_family(if cfg!(target_os = "macos") {
                                    "Menlo"
                                } else {
                                    "Consolas"
                                })
                                .text_size(px(11.))
                                .text_color(ui::tokens::text_secondary())
                                .whitespace_normal()
                                .child(action_source::HOST_API_DOCS),
                        ),
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .when(has_err, |editor| editor.border_1().border_color(ui::tokens::danger()))
                    .child(self.workbench_ui.action_source_input.clone()),
            )
            .when_some(self.workbench_ui.action_source_error.clone(), |d, err| {
                d.child(
                    div()
                        .id("src-parse-notice")
                        .max_h(relative(0.22))
                        .overflow_y_scroll()
                        .whitespace_normal()
                        .flex_none()
                        .px_3()
                        .py_1()
                        .bg(ui::tokens::subtle())
                        .border_t_1()
                        .border_color(ui::tokens::border_soft())
                        .text_size(px(12.))
                        .text_color(ui::tokens::danger())
                        .child(format!("源码解析提示：{err}")),
                )
            })
            .into_any_element()
    }

    fn designer_preview_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .bg(ui::tokens::card())
            .border_1()
            .border_color(ui::tokens::border_soft())
            .child(label("使用样例参数在 QuickJS 沙箱中试运行预览"))
            .child(
                ui::primary_button("action-open-sample", "play", "试运行测试").on_click(
                    cx.listener(|this, _, window, cx| {
                        if let Err(error) = this.open_action_sample(window, cx) {
                            this.show_toast(&format!("无法试填：{error:#}"), true, cx);
                        }
                    }),
                ),
            )
            .when(!self.workbench_action_test_result.is_empty(), |d| {
                d.child(
                    div()
                        .p_3()
                        .rounded(px(ui::metrics::RADIUS_CONTROL))
                        .bg(ui::tokens::subtle())
                        .text_size(px(12.))
                        .child(self.workbench_action_test_result.clone()),
                )
            })
            .into_any_element()
    }

    fn action_schema_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div().w_full().flex().flex_col().gap_4().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!(
                            "输入参数 ({})",
                            self.workbench_action_input_rows.len()
                        )),
                )
                .child(
                    ui::icon_button("designer-add", "plus", "添加参数").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.workbench_add_action_input(window, cx);
                            this.workbench_sync_to_source(window, cx);
                        },
                    )),
                ),
        );

        for (index, input) in self.workbench_action_input_rows.iter().enumerate() {
            let kind = input.kind;
            let show_choices = matches!(kind, InputKind::Choice | InputKind::MultiChoice);
            let show_ext = kind == InputKind::File;
            body = body.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::card())
                    .border_1()
                    .border_color(ui::tokens::border())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(badge(format!("参数 #{}", index + 1), true, false))
                            .child(badge(input_kind_label(kind), false, false))
                            .child(div().flex_1())
                            .child(
                                ui::check_toggle(
                                    ("designer-required", index),
                                    "必填",
                                    input.required,
                                )
                                .h(px(ui::metrics::CONTROL_H_SM))
                                .py(px(4.))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.workbench_toggle_action_input_required(index, cx);
                                        this.workbench_sync_to_source(window, cx);
                                    },
                                )),
                            )
                            .child(
                                ui::check_toggle(
                                    ("designer-advanced", index),
                                    "高级项",
                                    input.advanced,
                                )
                                .h(px(ui::metrics::CONTROL_H_SM))
                                .py(px(4.))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.workbench_toggle_action_input_advanced(index, cx);
                                        this.workbench_sync_to_source(window, cx);
                                    },
                                )),
                            )
                            .when(index > 0, |row| {
                                row.child(
                                    ui::icon_button(
                                        ("designer-param-up", index),
                                        "chevron-up",
                                        "上移参数",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.workbench_move_action_input(
                                                index,
                                                index - 1,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                            .when(index + 1 < self.workbench_action_input_rows.len(), |row| {
                                row.child(
                                    ui::icon_button(
                                        ("designer-param-down", index),
                                        "chevron-down",
                                        "下移参数",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.workbench_move_action_input(
                                                index,
                                                index + 1,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                            .child(
                                ui::icon_button(("designer-remove", index), "trash-2", "移除参数")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.workbench_remove_action_input(index, cx);
                                        this.workbench_sync_to_source(window, cx);
                                    })),
                            ),
                    )
                    .child(three_fields(
                        field(
                            "显示名称",
                            div()
                                .relative()
                                .when(index == 0, |slot| {
                                    slot.children(ui::layout_probe("workbench-action-param-name"))
                                })
                                .child(ui::form_input(&input.label).w_full()),
                        ),
                        field("参数标识", ui::form_input(&input.id).w_full()),
                        field(
                            "参数类型",
                            div()
                                .relative()
                                .when(index == 0, |slot| {
                                    slot.children(ui::layout_probe("workbench-action-param-kind"))
                                })
                                .child(
                                    ui::SelectButton::new(
                                        ("designer-kind", index),
                                        input_kind_label(kind),
                                    )
                                    .w_full()
                                    .popup_menu(
                                        move |mut menu, _, _| {
                                            for candidate in ALL_KINDS {
                                                menu = menu.menu_with_check(
                                                    input_kind_label(candidate),
                                                    candidate == kind,
                                                    Box::new(WorkbenchSetActionInputKind {
                                                        index,
                                                        kind: candidate,
                                                    }),
                                                );
                                            }
                                            menu
                                        },
                                    ),
                                ),
                        ),
                    ))
                    .when(show_choices, |row| {
                        row.child(
                            field("固定选项", ui::form_input(&input.choices).w_full())
                                .child(label("用 | 分隔，流程中生成下拉选择")),
                        )
                    })
                    .when(show_ext, |row| {
                        row.child(
                            field("允许文件格式筛选", ui::form_input(&input.choices).w_full())
                                .child(label("用 | 分隔，例如 mp3 | flac | wav，留空不限")),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap_3()
                            .child(div().flex_1().min_w(px(180.)).child(field(
                                "默认值",
                                Self::render_input_default(
                                    input,
                                    InputEditorScope::Action,
                                    index,
                                    cx,
                                ),
                            )))
                            .child(div().flex_1().min_w(px(180.)).child(field(
                                "输入提示",
                                ui::form_input(&input.placeholder).w_full(),
                            ))),
                    )
                    .when(
                        kind == InputKind::Number
                            || super::input_validation::supports_text_rules(kind),
                        |card| {
                            let rules = &input.validation;
                            let mut custom_rules = 0usize;
                            if !rules.min.read(cx).value().trim().is_empty() {
                                custom_rules += 1;
                            }
                            if !rules.max.read(cx).value().trim().is_empty() {
                                custom_rules += 1;
                            }
                            if kind == InputKind::Number && rules.integer_only {
                                custom_rules += 1;
                            }
                            if super::input_validation::supports_text_rules(kind)
                                && rules.format != super::input_validation::FormatChoice::Any
                            {
                                custom_rules += 1;
                            }
                            if !rules.message.read(cx).value().trim().is_empty() {
                                custom_rules += 1;
                            }
                            let has_err = input
                                .to_input(cx)
                                .and_then(|inp| super::validate_input_definition(&inp))
                                .is_err();
                            let expanded = self
                                .workbench_ui
                                .action_param_validation_expanded
                                .contains(&index)
                                || has_err;
                            let body = if expanded {
                                vec![
                                    Self::render_validation_rules(input, index, cx)
                                        .into_any_element(),
                                ]
                            } else {
                                Vec::new()
                            };
                            card.child(ui::advanced_section(
                                ui::advanced_toggle_row(
                                    ("designer-validation-adv", index),
                                    "输入校验规则（高级）",
                                    if expanded {
                                        "收起"
                                    } else {
                                        "展开自定义校验"
                                    },
                                    custom_rules,
                                    has_err,
                                    expanded,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if !this
                                            .workbench_ui
                                            .action_param_validation_expanded
                                            .remove(&index)
                                        {
                                            this.workbench_ui
                                                .action_param_validation_expanded
                                                .insert(index);
                                        }
                                        cx.notify();
                                    },
                                )),
                                expanded,
                                body,
                            ))
                        },
                    ),
            );
        }

        // Output ports section
        body = body.child(
            div()
                .mt_2()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!(
                            "输出端口定义 ({})",
                            self.workbench_ui.action_output_rows.len()
                        )),
                )
                .child(
                    ui::icon_button("designer-add-output", "plus", "添加输出端口").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.workbench_add_action_output(window, cx)
                        }),
                    ),
                ),
        );

        if self.workbench_ui.action_output_rows.is_empty() {
            body = body.child(label(
                "尚未声明输出端口。声明输出后，在可视化流程图中可将该输出直接连线给后续动作。",
            ));
        }

        for (index, out) in self.workbench_ui.action_output_rows.iter().enumerate() {
            let kind = out.kind;
            body = body.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::card())
                    .border_1()
                    .border_color(ui::tokens::border())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(badge(format!("输出 #{}", index + 1), false, false))
                            .child(
                                ui::icon_button(
                                    ("designer-out-remove", index),
                                    "trash-2",
                                    "移除输出",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.workbench_remove_action_output(index, window, cx)
                                    },
                                )),
                            ),
                    )
                    .child(three_fields(
                        field("输出标识", ui::form_input(&out.id).w_full()),
                        field("显示名称", ui::form_input(&out.label).w_full()),
                        field(
                            "输出类型",
                            ui::SelectButton::new(
                                ("designer-out-kind", index),
                                input_kind_label(kind),
                            )
                            .w_full()
                            .popup_menu(move |mut menu, _, _| {
                                for candidate in ALL_KINDS {
                                    menu = menu.menu_with_check(
                                        input_kind_label(candidate),
                                        candidate == kind,
                                        Box::new(WorkbenchSetActionOutputKind {
                                            index,
                                            kind: candidate,
                                        }),
                                    );
                                }
                                menu
                            }),
                        ),
                    )),
            );
        }

        body.into_any_element()
    }
}
