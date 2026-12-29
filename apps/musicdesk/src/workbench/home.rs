use super::*;
use gpui_component::scroll::ScrollableElement;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum WorkbenchPage {
    #[default]
    Home,
    Workflow,
    Actions,
    History,
}

struct FlowRow {
    id: String,
    name: String,
    summary: String,
    blocked: bool,
}

fn section(
    title: &'static str,
    summary: String,
    actions: Div,
    content: AnyElement,
    header_probe: &'static str,
    section_probe: &'static str,
    stack_tools: bool,
) -> Div {
    div()
        .children(ui::layout_probe(section_probe))
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .children(ui::layout_probe(header_probe))
                .w_full()
                .flex_none()
                .flex()
                .when(stack_tools, |header| header.flex_col().items_start())
                .when(!stack_tools, |header| header.items_center())
                .gap_1()
                .py_2()
                .child(
                    div()
                        .when(!stack_tools, |title| title.flex_1())
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(label(summary).min_w_0().truncate()),
                )
                .child(actions.flex_none().max_w_full().flex_wrap()),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .overflow_hidden()
                .bg(ui::tokens::card())
                .border_1()
                .border_color(ui::tokens::border())
                .rounded(px(ui::metrics::RADIUS_CARD))
                .child(content),
        )
}

impl crate::MusicDesk {
    fn workbench_chat_width(&self) -> f32 {
        self.workbench_ui
            .chat_drawer_width
            .clamp(250., (self.workspace_width * 0.62).max(260.))
    }

    pub(crate) fn render_workbench_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .children(ui::layout_probe("workbench-root"));
        if self.workbench_page == WorkbenchPage::Home {
            let split = self.workspace_width >= 1060.;
            let chat = self.workbench_chat_open;
            let home_pane = ui::fade_box(
                "wb-page-home",
                self.anim.wb_page_seq,
                self.workbench_home(cx),
            );
            if !chat {
                body = body.child(home_pane);
            } else {
                let mut content = div().flex_1().min_h_0().min_w_0().w_full().flex();
                if split {
                    content = content.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(home_pane),
                    );
                }
                let chat_w = self.workbench_chat_width();
                let chat_panel = div()
                    .when(split, |d| d.w(px(chat_w)).flex_none())
                    .when(!split, |d| d.flex_1())
                    .min_w_0()
                    .min_h_0()
                    .border_l_1()
                    .border_color(ui::tokens::border())
                    .children(ui::layout_probe("workbench-chat-pane"))
                    .child(self.render_workbench_ai(window, cx));
                if split {
                    content = content.child(
                        div()
                            .id("wb-home-chat-splitter")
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
                                        Some(super::WorkbenchSplitter::ChatDrawer);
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
                    );
                }
                content = content.child(ui::slide_panel(
                    "wb-home-chat-slide",
                    true,
                    self.workbench_ui.chat_anim_seq,
                    chat_panel,
                ));
                body = body.child(content);
            }
        } else if self.workbench_page == WorkbenchPage::Actions {
            body = body.child(ui::fade_box(
                "wb-page-actions",
                self.anim.wb_page_seq,
                self.render_action_library(cx),
            ));
        } else if self.workbench_page == WorkbenchPage::History {
            body = body.child(ui::fade_box(
                "wb-page-history",
                self.anim.wb_page_seq,
                self.render_run_history(cx),
            ));
        } else {
            let split = self.workspace_width >= 1060.;
            let chat = self.workbench_chat_open;
            let flow_title = self
                .workbench_state
                .workflows
                .iter()
                .find(|flow| Some(flow.id.as_str()) == self.workbench_selected.as_deref())
                .map(|flow| flow.name.clone())
                .unwrap_or_else(|| "流程草稿".into());
            body = body.child(ui::page_header_parts(
                vec![
                    ui::icon_button("wb-editor-back", "arrow-left", "返回工作台")
                        .on_click(cx.listener(|this, _, _, cx| this.workbench_return_home(cx)))
                        .into_any_element(),
                ],
                flow_title,
                Some("可视化流程与参数编排 · 保存后生效".into()),
                vec![
                    div()
                        .children(ui::layout_probe("workbench-chat-toggle"))
                        .child(
                            ui::icon_button_active(
                                "wb-chat-toggle",
                                "sparkles",
                                if chat {
                                    if split {
                                        "收起智能体助手"
                                    } else {
                                        "返回流程编辑"
                                    }
                                } else {
                                    "打开智能体助手"
                                },
                                chat,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workbench_chat_open = !this.workbench_chat_open;
                                if this.workbench_chat_open {
                                    this.workbench_ui.chat_anim_seq =
                                        this.workbench_ui.chat_anim_seq.wrapping_add(1);
                                }
                                cx.notify();
                            })),
                        )
                        .into_any_element(),
                ],
            ));
            let mut content = div().flex_1().min_h_0().min_w_0().w_full().flex();
            if !chat || split {
                content = content.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(self.render_workflow_editor(cx)),
                );
            }
            if chat {
                let chat_w = self.workbench_chat_width();
                let chat_panel = div()
                    .when(split, |d| d.w(px(chat_w)).flex_none())
                    .when(!split, |d| d.flex_1())
                    .min_w_0()
                    .min_h_0()
                    .border_l_1()
                    .border_color(ui::tokens::border())
                    .children(ui::layout_probe("workbench-chat-pane"))
                    .child(self.render_workbench_ai(window, cx));
                if split {
                    content = content.child(
                        div()
                            .id("wb-chat-splitter")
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
                                        Some(super::WorkbenchSplitter::ChatDrawer);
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
                    );
                }
                content = content.child(ui::slide_panel(
                    "wb-chat-slide",
                    true,
                    self.workbench_ui.chat_anim_seq,
                    chat_panel,
                ));
            }
            body = body.child(content);
        }
        if self.workbench_ui.action_picker.is_some() {
            body = body.child(self.render_action_picker_modal(cx));
        }
        if self.workbench_pending_action_import.is_some() {
            body = body.child(self.render_action_import_review(cx));
        }
        if self.workbench_pending_flow_import.is_some() {
            body = body.child(self.render_flow_import_review(cx));
        }
        if self.workbench_run_dialog.is_some() {
            body = body.child(self.render_run_dialog(cx));
        }
        body.into_any_element()
    }

    pub(crate) fn workbench_open_editor(&mut self, cx: &mut Context<Self>) {
        self.workbench_begin_draft();
        self.workbench_page = WorkbenchPage::Workflow;
        cx.notify();
    }

    pub(crate) fn workbench_show_catalog(&mut self, cx: &mut Context<Self>) {
        self.workbench_page = WorkbenchPage::Actions;
        cx.notify();
    }

    pub(crate) fn workbench_return_home(&mut self, cx: &mut Context<Self>) {
        if self.workbench_page == WorkbenchPage::Workflow {
            self.workbench_discard_draft();
        }
        self.workbench_page = WorkbenchPage::Home;
        cx.notify();
    }

    pub(crate) fn open_workflow(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == id)
            .cloned()
        else {
            return;
        };
        self.workbench_selected = Some(flow.id.clone());
        self.workbench_open_editor(cx);
        self.workbench_selected_step = None;
        self.workbench_load_flow_inputs(&flow, window, cx);
        self.workbench_name_input
            .update(cx, |input, cx| input.set_value(flow.name, window, cx));
        self.workbench_parallelism_input.update(cx, |input, cx| {
            input.set_value(flow.parallelism.to_string(), window, cx)
        });
        cx.notify();
    }

    fn flow_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let actions = self.workbench_action_revisions();
        let rows = self
            .workbench_state
            .workflows
            .iter()
            .map(|flow| {
                let active = flow
                    .steps
                    .iter()
                    .filter(|step| step.enabled)
                    .collect::<Vec<_>>();
                let blocked = active.is_empty()
                    || active.iter().any(|step| {
                        resolve_action(step, &actions)
                            .is_none_or(|a| action_block_reason(a).is_some())
                    });
                let mut summary =
                    format!("{} · {} 步", flow.work_file_policy().label(), active.len());
                if !flow.runtime_inputs.is_empty() {
                    summary.push_str(" · 运行时填写");
                }
                if let Some(badge) = self.workbench_triggers.get(&flow.id).summary_badge() {
                    summary.push_str(" · ");
                    summary.push_str(&badge);
                }
                if blocked {
                    summary.push_str(" · 待配置");
                }
                FlowRow {
                    id: flow.id.clone(),
                    name: flow.name.clone(),
                    summary,
                    blocked,
                }
            })
            .collect::<Vec<_>>();
        let row_count = rows.len();
        let list_len = if row_count > 1 {
            row_count + 1
        } else {
            row_count
        };
        let entity = cx.entity().downgrade();
        let list = uniform_list("flow-table", list_len, move |range, _, cx| {
            entity
                .update(cx, |this, cx| {
                    range
                        .map(|index| {
                            if index >= rows.len() {
                                return div()
                                    .id("workbench-flow-tail-drop")
                                    .w_full()
                                    .h(px(14.))
                                    .border_t_2()
                                    .border_color(rgba(0x00000000))
                                    .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                                        d.border_color(ui::tokens::accent())
                                            .bg(ui::tokens::accent_soft())
                                    })
                                    .on_drop(cx.listener(
                                        |this, drag: &WorkbenchReorderDrag, _, cx| {
                                            if drag.kind == WorkbenchReorderKind::Workflow {
                                                this.workbench_reorder_flow_to_end(&drag.id, cx);
                                            }
                                        },
                                    ))
                                    .into_any_element();
                            }
                            let row = &rows[index];
                            let id = row.id.clone();
                            let target = id.clone();
                            let run = id.clone();
                            let remove = id.clone();
                            let is_selected = this.workbench_selected.as_ref() == Some(&id);
                            let owner_pkg = crate::packages::owner_of_workflow(&id);
                            div()
                                .id(SharedString::from(format!("workbench-flow-{id}")))
                                .children(ui::layout_probe("workbench-flow-item"))
                                .w_full()
                                .h(px(44.))
                                .pl_2()
                                .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                                .flex()
                                .gap_2()
                                .items_center()
                                .cursor(CursorStyle::OpenHand)
                                .when(is_selected, |d| d.bg(ui::tokens::accent_soft()))
                                .hover(|d| d.bg(ui::tokens::subtle()))
                                .child(ui::icon("grip", 13., ui::tokens::text_tertiary()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .truncate()
                                                        .child(row.name.clone()),
                                                )
                                                .when_some(owner_pkg, |d, (pkg_id, pkg_name)| {
                                                    d.child(
                                                        div()
                                                            .id(("flow-owner", index))
                                                            .flex_none()
                                                            .px(px(6.))
                                                            .py(px(1.))
                                                            .rounded(px(99.))
                                                            .bg(ui::tokens::accent_soft())
                                                            .text_size(px(10.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(ui::tokens::accent())
                                                            .cursor_pointer()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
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
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_ellipsis()
                                                .text_color(ui::tokens::text_secondary())
                                                .child(row.summary.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child(
                                            ui::icon_button(("run", index), "play", "运行流程")
                                                .when(!row.blocked, |d| {
                                                    d.on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.workbench_prepare_run(
                                                                &run, window, cx,
                                                            );
                                                        },
                                                    ))
                                                })
                                                .when(row.blocked, |d| {
                                                    d.opacity(0.35).cursor_default()
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child(
                                            ui::icon_button(
                                                ("delete-flow", index),
                                                "trash-2",
                                                "删除流程",
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let mut next = this.workbench_state.clone();
                                                    next.workflows.retain(|f| f.id != remove);
                                                    if this.workbench_apply_candidate(next, cx) {
                                                        crate::packages::on_workflow_deleted(
                                                            &remove,
                                                        );
                                                        if this.workbench_selected.as_ref()
                                                            == Some(&remove)
                                                        {
                                                            this.workbench_selected = None;
                                                        }
                                                    }
                                                    cx.notify();
                                                }),
                                            ),
                                        ),
                                )
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        if event.click_count() >= 2 {
                                            this.open_workflow(&id, window, cx);
                                        } else {
                                            this.workbench_selected = Some(id.clone());
                                            cx.notify();
                                        }
                                    },
                                ))
                                .on_drag(
                                    WorkbenchReorderDrag {
                                        kind: WorkbenchReorderKind::Workflow,
                                        id: row.id.clone(),
                                    },
                                    {
                                        let name = row.name.clone();
                                        move |_, _, _, cx| {
                                            cx.new(|_| WorkbenchDragPreview(name.clone().into()))
                                        }
                                    },
                                )
                                .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                                    d.border_t_2().border_color(ui::tokens::accent())
                                })
                                .on_drop(cx.listener(
                                    move |this, drag: &WorkbenchReorderDrag, _, cx| {
                                        if drag.kind == WorkbenchReorderKind::Workflow {
                                            cx.stop_propagation();
                                            this.workbench_reorder_flow(&drag.id, &target, cx);
                                        }
                                    },
                                ))
                                .into_any_element()
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .size_full()
        .track_scroll(&self.scrollers.workbench_flows);
        let scroll_y =
            -f32::from(ScrollHandleOffsetable::offset(&self.scrollers.workbench_flows).y);
        let list_end_y = (row_count as f32 * 44. - scroll_y).max(0.);
        let tail_blank_overlay = (row_count >= 2).then(|| {
            div()
                .id("workbench-flow-tail-overlay")
                .absolute()
                .top(px(list_end_y))
                .left_0()
                .right_0()
                .bottom_0()
                .border_t_2()
                .border_color(rgba(0x00000000))
                .drag_over::<WorkbenchReorderDrag>(|d, _, _, _| {
                    d.border_color(ui::tokens::accent())
                        .bg(ui::tokens::accent_soft())
                })
                .on_drop(cx.listener(|this, drag: &WorkbenchReorderDrag, _, cx| {
                    if drag.kind == WorkbenchReorderKind::Workflow {
                        cx.stop_propagation();
                        this.workbench_reorder_flow_to_end(&drag.id, cx);
                    }
                }))
                .into_any_element()
        });
        ui::list_viewport(
            &self.scrollers.workbench_flows_motion,
            &self.scrollers.workbench_flows_bar,
            &self.scrollers.workbench_flows,
            Some("workbench-flow-list"),
            tail_blank_overlay,
            list.into_any_element(),
        )
        .into_any_element()
    }

    pub(super) fn workbench_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let library_import_tip = if self.selected_paths.is_empty() {
            "从本地曲库导入全部歌曲"
        } else {
            "从本地曲库导入选中歌曲"
        };
        let file_tools =
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    ui::icon_button("workbench-import-library", "library", library_import_tip)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_import_from_library(cx);
                        })),
                )
                .child(
                    ui::icon_button("workbench-import-files", "file-input", "导入文件").on_click(
                        cx.listener(|this, _, window, cx| this.workbench_pick_files(window, cx)),
                    ),
                )
                .child(
                    ui::icon_button("workbench-import-folder", "folder", "管理工作文件夹")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_overlay(crate::overlays::Overlay::WorkbenchFolders, cx);
                        })),
                )
                .child(self.workbench_sort_menu())
                .when(!self.workbench_selected_assets.is_empty(), |d| {
                    d.child(
                        ui::icon_button("remove-selection", "trash-2", "从工作区移除选中项")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let mut next = this.workbench_state.clone();
                                next.assets
                                    .retain(|p| !this.workbench_selected_assets.contains(p));
                                if this.workbench_apply_candidate(next, cx) {
                                    this.workbench_selected_assets.clear();
                                }
                                cx.notify();
                            })),
                    )
                });
        let flow_tools =
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(Self::bulk_export_button("workbench-bulk-export", cx))
                .child(
                    ui::icon_button("workbench-new-flow", "plus", "新建空白流程").on_click(
                        cx.listener(|this, _, window, cx| this.workbench_add_flow(window, cx)),
                    ),
                )
                .child(
                    ui::SelectButton::icon_only(
                        "workbench-template-flow",
                        "blocks",
                        "从内置模板新建流程",
                    )
                    .popup_menu(|mut menu, _, _| {
                        for (idx, title) in super::BUILTIN_WORKFLOW_TEMPLATES.iter().enumerate() {
                            menu = menu.menu(
                                *title,
                                Box::new(super::WorkbenchCreateTemplateFlow {
                                    template_index: idx,
                                }),
                            );
                        }
                        menu
                    }),
                )
                .child(
                    ui::icon_button("workbench-ai-new", "sparkles", "AI 创建流程").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.workbench_ai
                                .start_new_session("AI 创建流程", None, None);
                            this.workbench_add_flow(window, cx);
                            this.workbench_chat_open = true;
                            this.workbench_ui.chat_anim_seq =
                                this.workbench_ui.chat_anim_seq.wrapping_add(1);
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    ui::icon_button("workbench-import-flow", "file-input", "导入流程 / 扩展包")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_import_flow(window, cx)
                        })),
                )
                .child(
                    ui::icon_button("workbench-export-flow", "file-output", "导出所选流程")
                        .when(self.workbench_selected.is_some(), |d| {
                            d.on_click(cx.listener(|this, _, window, cx| {
                                this.workbench_export_flow(window, cx)
                            }))
                        })
                        .when(self.workbench_selected.is_none(), |d| d.opacity(0.35)),
                );
        let files = if self.workbench_state.assets.is_empty() {
            ui::empty_state(
                "file-audio",
                "暂无工作文件",
                "拖入音频、添加工作目录或从曲库导入",
            )
            .into_any_element()
        } else {
            self.work_files_list(cx)
        };
        let flows = if self.workbench_state.workflows.is_empty() {
            ui::empty_state(
                "blocks",
                "暂无自动化流程",
                "右上角新建流程、套用模板或用 AI 创建",
            )
            .into_any_element()
        } else {
            self.flow_table(cx)
        };
        let recent_run = self
            .workbench_ui
            .run_history
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .and_then(|entries| entries.first())
            .map(|entry| {
                format!(
                    "最近运行：{}（成功 {} · 跳过 {} · 失败 {}）",
                    entry.workflow_name, entry.succeeded, entry.skipped, entry.failed
                )
            })
            .unwrap_or_else(|| "双击流程进入卡片式编辑器 · 右侧可打开运行历史或动作库".into());
        div()
            .id("workbench-home")
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.workbench_import_external(paths.paths().to_vec(), cx)
            }))
            .child(ui::page_header(
                "工作台",
                Some("批量处理、自定义流程与 AI 编排".into()),
                vec![
                    ui::icon_button("workbench-open-history", "timer", "运行历史")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_page = WorkbenchPage::History;
                            this.workbench_ui.expanded_run = None;
                            this.workbench_load_run_history(cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                    ui::icon_button("workbench-manage-actions", "settings-2", "管理动作库")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.workbench_open_action_library(window, cx)
                        }))
                        .into_any_element(),
                    ui::icon_button_active(
                        "wb-home-chat-toggle",
                        "sparkles",
                        if self.workbench_chat_open {
                            "收起智能体助手"
                        } else {
                            "打开智能体助手"
                        },
                        self.workbench_chat_open,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workbench_chat_open = !this.workbench_chat_open;
                        if this.workbench_chat_open {
                            this.workbench_ui.chat_anim_seq =
                                this.workbench_ui.chat_anim_seq.wrapping_add(1);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
                ],
            ))
            .when_some(self.workbench_state.storage_error.clone(), |d, error| {
                d.child(
                    div()
                        .px(px(ui::metrics::GUTTER))
                        .pb_2()
                        .text_color(ui::tokens::danger())
                        .child(error),
                )
            })
            .when_some(
                {
                    let mut watch_count = 0usize;
                    let mut schedule_count = 0usize;
                    for flow in &self.workbench_state.workflows {
                        let t = self.workbench_triggers.get(&flow.id);
                        if t.on_folder_change {
                            watch_count += 1;
                        }
                        if t.schedule_enabled {
                            schedule_count += 1;
                        }
                    }
                    let total = watch_count + schedule_count;
                    (total > 0).then(|| {
                        let mut parts = Vec::new();
                        if watch_count > 0 {
                            parts.push(format!("目录监视 {watch_count}"));
                        }
                        if schedule_count > 0 {
                            parts.push(format!("定时调度 {schedule_count}"));
                        }
                        format!("自动触发运行中 · {}", parts.join(" · "))
                    })
                },
                |d, summary| {
                    d.child(
                        div().px(px(ui::metrics::GUTTER)).pb_2().child(
                            div()
                                .w_full()
                                .px_3()
                                .py(px(6.))
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .bg(ui::tokens::subtle())
                                .border_1()
                                .border_color(ui::tokens::border_soft())
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(ui::icon("timer", 13., ui::tokens::accent()))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(ui::tokens::text_secondary())
                                        .child(summary),
                                ),
                        ),
                    )
                },
            )
            .child({
                let chat_w = if self.workbench_chat_open && self.workspace_width >= 1060. {
                    self.workbench_chat_width() + 8.
                } else {
                    0.
                };
                let home_width = self.workspace_width - chat_w;
                let stack_panels = self.compact_layout || home_width < 760.;
                let gutter = if stack_panels {
                    12.
                } else {
                    ui::metrics::GUTTER
                };
                let avail_w = home_width - gutter * 2. - 10.;
                let left_w = (avail_w * self.workbench_ui.home_left_ratio)
                    .clamp(220., (avail_w - 240.).max(220.));
                // Move both toolbars below their titles together so the lists stay aligned.
                let stack_tools = !stack_panels && left_w.min(avail_w - left_w) < 320.;
                let left_section = section(
                    "工作文件",
                    format!("{} 项", self.workbench_state.assets.len()),
                    file_tools,
                    files,
                    "workbench-files-header",
                    "workbench-files-panel",
                    stack_tools,
                );
                let right_section = section(
                    "自动化流程",
                    format!("{} 个", self.workbench_state.workflows.len()),
                    flow_tools,
                    flows,
                    "workbench-flow-header",
                    "workbench-flow-panel",
                    stack_tools,
                );
                let container = div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(gutter))
                    .pb_3()
                    .flex();
                if stack_panels {
                    container
                        .flex_col()
                        .gap_3()
                        .child(left_section)
                        .child(right_section)
                } else {
                    container
                        .child(
                            div()
                                .w(px(left_w))
                                .flex_none()
                                .h_full()
                                .min_h_0()
                                .flex()
                                .child(left_section),
                        )
                        .child(
                            div()
                                .id("wb-home-splitter")
                                .w(px(10.))
                                .h_full()
                                .flex_none()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.workbench_ui.active_splitter =
                                            Some(super::WorkbenchSplitter::HomePanels);
                                        cx.notify();
                                    }),
                                )
                                .hover(|d| d.bg(ui::tokens::subtle()))
                                .child(
                                    div()
                                        .w(px(2.))
                                        .h(px(36.))
                                        .rounded(px(2.))
                                        .bg(ui::tokens::border()),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(240.))
                                .h_full()
                                .min_h_0()
                                .flex()
                                .child(right_section),
                        )
                }
            })
            .child(ui::status_bar(
                format!(
                    "工作文件 {} 项（已选 {}） · 流程 {} 个",
                    self.workbench_state.assets.len(),
                    self.workbench_selected_assets.len(),
                    self.workbench_state.workflows.len()
                ),
                vec![
                    ui::overflow_text(
                        "wb-recent-run",
                        recent_run,
                        12.,
                        FontWeight::NORMAL,
                        ui::tokens::text_secondary(),
                        None,
                        true,
                    )
                    .flex_1()
                    .into_any_element(),
                ],
            ))
            .into_any_element()
    }

    pub(crate) fn workbench_load_run_history(&mut self, cx: &mut Context<Self>) {
        self.workbench_ui.run_history_revision =
            self.workbench_ui.run_history_revision.wrapping_add(1);
        let revision = self.workbench_ui.run_history_revision;
        let task = self
            .runtime
            .spawn_blocking(|| super::run_plan::load_run_history(100));
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .context("读取运行历史任务异常")
                .and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if this.workbench_ui.run_history_revision == revision {
                    this.workbench_ui.run_history =
                        Some(result.map_err(|error| format!("{error:#}")));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn render_run_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let content: AnyElement =
            match self.workbench_ui.run_history.as_ref() {
                None => ui::empty_state("timer", "正在读取运行历史…", "").into_any_element(),
                Some(Err(error)) => div()
                    .p_4()
                    .text_color(ui::tokens::danger())
                    .child(format!("无法读取运行历史：{error}"))
                    .into_any_element(),
                Some(Ok(entries)) if entries.is_empty() => ui::empty_state(
                    "timer",
                    "暂无运行历史",
                    "执行流程后，可以在这里展开执行日志和报错。",
                )
                .into_any_element(),
                Some(Ok(entries)) => div()
                    .id("wb-history-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pl(px(ui::metrics::GUTTER))
                    .pr(px(ui::metrics::GUTTER + ui::metrics::SCROLLBAR_GUTTER))
                    .py_3()
                    .children(entries.iter().enumerate().map(|(idx, entry)| {
                        let expanded = self.workbench_ui.expanded_run == Some(idx);
                        let time_str = chrono::DateTime::from_timestamp(entry.timestamp as i64, 0)
                            .map(|d| {
                                d.with_timezone(&chrono::Local)
                                    .format("%Y/%m/%d %H:%M:%S")
                                    .to_string()
                            })
                            .unwrap_or_else(|| "—".into());
                        div()
                            .id(("wb-history-row", idx))
                            .w_full()
                            .min_w_0()
                            .p_3()
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .bg(ui::tokens::card())
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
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
                                            .gap_1()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(entry.workflow_name.clone()),
                                            )
                                            .child(label(format!("执行时间：{time_str}"))),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(ui::tokens::success())
                                                    .child(format!("成功 {}", entry.succeeded)),
                                            )
                                            .child(label(format!("跳过 {}", entry.skipped)))
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(if entry.failed > 0 {
                                                        ui::tokens::danger()
                                                    } else {
                                                        ui::tokens::text_tertiary()
                                                    })
                                                    .child(format!("失败 {}", entry.failed)),
                                            )
                                            .when(entry.failed > 0, |bar| {
                                                let has_ai = self.has_ai_configured();
                                                let diag_flow_id = entry.workflow_id.clone();
                                                let diag_flow_name = entry.workflow_name.clone();
                                                let diag_run_id = entry.run_id.clone();
                                                let diag_entries = entry.entries.clone();
                                                bar.child(
                                                    ui::icon_button(
                                                        ("wb-history-ai-diagnose", idx),
                                                        "sparkles",
                                                        if has_ai {
                                                            "AI 自动诊断与修复"
                                                        } else {
                                                            "复制 AI 修复提示词"
                                                        },
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.workbench_diagnose_failure(
                                                                &diag_flow_id,
                                                                &diag_flow_name,
                                                                Some(diag_run_id.as_str()),
                                                                &diag_entries,
                                                                false,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                            .child(
                                                ui::icon_button_active(
                                                    ("wb-history-expand", idx),
                                                    if expanded {
                                                        "chevron-up"
                                                    } else {
                                                        "chevron-down"
                                                    },
                                                    if expanded {
                                                        "收起日志详情"
                                                    } else {
                                                        "查看日志详情"
                                                    },
                                                    expanded,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.workbench_ui.expanded_run =
                                                        (!expanded).then_some(idx);
                                                    this.workbench_ui.run_log_limit = 100;
                                                    cx.notify();
                                                })),
                                            ),
                                    ),
                            )
                            .when(expanded, |row| {
                                row.child(self.run_log_panel(
                                    ("wb-history-log", idx),
                                    &entry.workflow_id,
                                    &entry.entries,
                                    cx,
                                ))
                            })
                    }))
                    .into_any_element(),
            };
        let has_entries = self
            .workbench_ui
            .run_history
            .as_ref()
            .is_some_and(|res| res.as_ref().is_ok_and(|items| !items.is_empty()));
        let confirm_clear = self.workbench_ui.clear_history_confirm;
        let mut header_actions: Vec<AnyElement> = Vec::new();
        if has_entries {
            if confirm_clear {
                header_actions.push(
                    ui::button("wb-history-clear-cancel", "取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_ui.clear_history_confirm = false;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                header_actions.push(
                    ui::primary_button("wb-history-clear-confirm", "trash-2", "确认清空全部")
                        .bg(ui::tokens::danger())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_ui.clear_history_confirm = false;
                            match super::run_plan::clear_run_history() {
                                Ok(()) => {
                                    this.workbench_ui.run_history_revision =
                                        this.workbench_ui.run_history_revision.wrapping_add(1);
                                    this.workbench_ui.expanded_run = None;
                                    this.workbench_ui.run_history = Some(Ok(Vec::new()));
                                    this.show_toast("已清空工作台运行历史与日志", false, cx);
                                }
                                Err(error) => {
                                    this.show_toast(
                                        &format!("清空运行历史失败：{error:#}"),
                                        true,
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            } else {
                header_actions.push(
                    ui::icon_button_danger("wb-history-clear", "trash-2", "清空全部运行历史与日志")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_ui.clear_history_confirm = true;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header_parts(
                vec![
                    ui::icon_button("wb-history-back", "arrow-left", "返回工作台")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workbench_ui.clear_history_confirm = false;
                            this.workbench_return_home(cx);
                        }))
                        .into_any_element(),
                ],
                "运行历史",
                Some("最近 100 次自动化流程执行记录".into()),
                header_actions,
            ))
            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
            .child(ui::status_bar("记录来源：workbench-runs.jsonl", Vec::new()))
            .into_any_element()
    }
}
