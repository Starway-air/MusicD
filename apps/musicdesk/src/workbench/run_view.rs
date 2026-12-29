use super::*;
use crate::MusicDesk;
use gpui_component::scroll::ScrollableElement;
use gpui_component::{Selectable, input::TextInput};
use serde_json::Value;

fn subtitle(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(ui::tokens::text_secondary())
        .whitespace_normal()
        .child(text.into())
}

fn section(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ui::tokens::text())
        .child(text.into())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "流程检查".into())
}

fn copy_error_button(id: impl Into<ElementId>, detail: String) -> impl IntoElement {
    ui::icon_button(id, "copy", "复制错误详情").on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(detail.clone()));
    })
}

fn row_error_details(row: &PreviewRow) -> Option<String> {
    let error = row.error.as_ref()?;
    let entries = row
        .log
        .iter()
        .filter(|entry| entry.failed)
        .map(run_plan::RunLogEntry::detail)
        .collect::<Vec<_>>();
    Some(if entries.is_empty() {
        format!("{}\n{error}", row.source.display())
    } else {
        entries.join("\n\n")
    })
}

pub(super) struct OutputReviewEditor {
    request: Arc<run_plan::OutputReview>,
    input: Option<Entity<crate::WrappedInputState>>,
    excluded: HashSet<usize>,
    error: Option<String>,
    submitted: bool,
}

impl RunDialog {
    pub(super) fn update_output_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MusicDesk>,
    ) {
        if let Some(request) = self.progress.pending_output() {
            if self
                .output_review
                .as_ref()
                .is_some_and(|editor| Arc::ptr_eq(&editor.request, &request))
            {
                return;
            }
            self.row_limit = 100;
            let cancelled = self.progress.is_cancelled();
            if cancelled {
                return;
            }
            let input = (!request.select_tracks).then(|| {
                let input = ui::wrapped_input(window, cx, 4, 10, "JSON 输出");
                let text = serde_json::to_string_pretty(&request.original).unwrap_or_default();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                input
            });
            let excluded = request.excluded_tracks.clone();
            self.output_review = Some(OutputReviewEditor {
                request,
                input,
                excluded,
                error: None,
                submitted: false,
            });
        } else {
            self.output_review = None;
        }
    }
}

impl MusicDesk {
    pub(super) fn render_run_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.workbench_run_dialog.as_ref() else {
            return div().into_any_element();
        };
        let sample = dialog.sample_action.is_some();
        let stage = if dialog.report.is_some() || dialog.executing {
            2
        } else if dialog.plan.is_some() || dialog.busy {
            1
        } else {
            0
        };
        let stages = if sample {
            &["样例参数", "预计效果"][..]
        } else {
            &["运行输入", "操作预览", "执行结果"][..]
        };
        let mut body = div().w_full().flex().flex_col().gap_3();
        if let Some(error) = &dialog.error {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        subtitle(error.clone())
                            .flex_1()
                            .min_w_0()
                            .text_color(ui::tokens::danger()),
                    )
                    .child(copy_error_button("run-dialog-copy-error", error.clone())),
            );
        }
        body = if let Some(editor) = &dialog.output_review {
            body.child(self.run_output_review_view(dialog, editor, cx))
        } else if dialog.busy {
            if dialog.executing {
                let completed = dialog
                    .progress
                    .completed
                    .load(std::sync::atomic::Ordering::Relaxed);
                let total = dialog
                    .progress
                    .total
                    .load(std::sync::atomic::Ordering::Relaxed);
                let stage_text = dialog.progress.stage();
                let ratio = if total > 0 {
                    (completed as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                body.child(
                    div()
                        .w_full()
                        .p_4()
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .bg(ui::tokens::card())
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(section(if stage_text.is_empty() {
                            "正在执行流程…".into()
                        } else {
                            stage_text
                        }))
                        .child(subtitle(if total > 0 {
                            format!("进度：{completed} / {total}")
                        } else {
                            "正在准备执行任务…".into()
                        }))
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(ui::tokens::subtle())
                                .overflow_hidden()
                                .child(div().h_full().w(relative(ratio)).bg(ui::tokens::accent())),
                        ),
                )
            } else {
                body.child(section("正在生成预览…"))
            }
        } else if let Some(report) = &dialog.report {
            body.child(self.run_result_view(dialog, report, cx))
        } else if let Some(plan) = &dialog.plan {
            if dialog.selecting_tracks {
                body.child(self.run_playlist_selection(dialog, plan, cx))
            } else {
                body.child(self.run_review_view(dialog, plan, cx))
            }
        } else {
            body.child(self.run_input_view(dialog, cx))
        };
        let can_run = !sample
            && !dialog.busy
            && !dialog.selecting_tracks
            && dialog.plan.as_ref().is_some_and(|plan| {
                plan.executable() && (!plan.high_risk() || dialog.permission_confirmed)
            });
        let mut footer = div()
            .w_full()
            .flex_none()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(ui::tokens::border())
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2();
        if dialog.selecting_tracks {
            footer = footer.child(
                ui::primary_button("playlist-selection-done", "check", "返回操作预览").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                            dialog.selecting_tracks = false;
                            dialog.row_limit = 100;
                        }
                        cx.notify();
                    }),
                ),
            );
        } else if !dialog.busy && dialog.report.is_none() {
            if dialog.plan.is_some() {
                footer = footer.child(ui::button("workbench-run-edit-input", "调整输入").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                            dialog.plan = None;
                            dialog.permission_confirmed = false;
                            dialog.error = None;
                            dialog.show_steps = false;
                            dialog.row_limit = 100;
                        }
                        cx.notify();
                    }),
                ));
                if !sample {
                    footer = footer.child(
                        div()
                            .relative()
                            .children(ui::layout_probe("workbench-run-confirm"))
                            .child(
                                ui::primary_button_state("run-execute", "play", "执行", can_run)
                                    .when(can_run, |button| {
                                        button.on_click(cx.listener(|this, _, window, cx| {
                                            this.workbench_execute_from_dialog(window, cx)
                                        }))
                                    }),
                            ),
                    );
                }
            } else {
                footer = footer.child(
                    div()
                        .relative()
                        .children(ui::layout_probe("workbench-run-preview"))
                        .child(
                            ui::button(
                                "run-preview",
                                if sample {
                                    "预览效果"
                                } else {
                                    "生成预览"
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.workbench_preview_run(cx))),
                        ),
                );
                if !sample {
                    footer = footer.child(
                        ui::primary_button("run-direct", "play", "直接执行（自动预检）").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.workbench_execute_from_dialog(window, cx)
                            }),
                        ),
                    );
                }
            }
        } else if dialog.executing {
            let cancelled = dialog
                .progress
                .cancelled
                .load(std::sync::atomic::Ordering::Relaxed);
            footer = footer.child(
                ui::button(
                    "workbench-run-cancel",
                    if cancelled {
                        "正在取消…"
                    } else {
                        "取消执行"
                    },
                )
                .when(!cancelled, |btn| {
                    btn.on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.workbench_run_dialog.as_ref() {
                            dialog
                                .progress
                                .cancelled
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        cx.notify();
                    }))
                }),
            );
            if !cancelled
                && dialog
                    .output_review
                    .as_ref()
                    .is_some_and(|editor| !editor.submitted)
            {
                footer = footer.child(
                    ui::primary_button("workbench-submit-output", "check", "提交并继续")
                        .on_click(cx.listener(|this, _, _, cx| this.workbench_submit_output(cx))),
                );
            }
        } else if dialog.report.is_some() {
            if dialog
                .report
                .as_ref()
                .is_some_and(|report| report.failed > 0)
            {
                footer = footer.child(ui::button("run-retry-input", "返回输入").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                            dialog.report = None;
                            dialog.show_steps = false;
                            dialog.row_limit = 100;
                        }
                        cx.notify();
                    }),
                ));
            }
            footer = footer.child(
                ui::primary_button("workbench-result-close", "check", "完成").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.workbench_dismiss_run(cx);
                    }),
                ),
            );
        }
        let toolbar = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                ui::overflow_text(
                    "wb-run-title",
                    dialog
                        .sample_action
                        .as_ref()
                        .map(|action| action.name.clone())
                        .unwrap_or_else(|| dialog.flow.name.clone()),
                    14.,
                    FontWeight::SEMIBOLD,
                    ui::tokens::text(),
                    None,
                    true,
                )
                .flex_1(),
            )
            .when(!dialog.executing, |row| {
                row.child(
                    ui::icon_button("workbench-run-close", "x", "关闭").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.workbench_dismiss_run(cx);
                        },
                    )),
                )
            });
        let progress = div()
            .flex_none()
            .w_full()
            .flex()
            .px_4()
            .gap_3()
            .border_b_1()
            .border_color(ui::tokens::border())
            .children(stages.iter().enumerate().map(|(index, text)| {
                div()
                    .pb_2()
                    .border_b_2()
                    .border_color(if index == stage {
                        ui::tokens::accent()
                    } else {
                        rgba(0x00000000)
                    })
                    .text_size(px(12.))
                    .text_color(if index == stage {
                        ui::tokens::text()
                    } else {
                        ui::tokens::text_tertiary()
                    })
                    .child(*text)
            }));
        let executing = dialog.executing;
        let panel = ui::dialog_panel()
            .id("workbench-run-panel")
            .w_full()
            .max_w(px(780.))
            .h_full()
            .max_h(px(640.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(ui::layout_probe("workbench-run-dialog"))
            .when(can_run, |view| {
                view.children(ui::layout_probe("workbench-run-ready"))
            })
            .child(toolbar)
            .child(progress)
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(ui::layout_probe("workbench-run-scroll"))
                    .child(
                        div()
                            .id((
                                "run-view-scroll",
                                if dialog.selecting_tracks {
                                    3
                                } else if dialog.output_review.is_some() {
                                    4
                                } else {
                                    stage
                                },
                            ))
                            .size_full()
                            .overflow_y_scrollbar()
                            .child(
                                div()
                                    .w_full()
                                    .pl_4()
                                    .pr(px(ui::metrics::SCROLLBAR_GUTTER + 6.))
                                    .py_4()
                                    .child(body),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .children(ui::layout_probe("workbench-run-footer"))
                    .child(footer),
            );
        ui::modal_scrim("workbench-run-surface")
            .p(px(16.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if !executing {
                        this.workbench_dismiss_run(cx);
                    }
                }),
            )
            .child(ui::dialog_entrance("workbench-run-modal-anim", panel))
            .into_any_element()
    }

    fn workbench_submit_output(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.workbench_run_dialog.as_mut() else {
            return;
        };
        let Some(editor) = dialog.output_review.as_mut() else {
            return;
        };
        let value = if let Some(input) = &editor.input {
            serde_json::from_str(input.read(cx).value().as_str()).context("JSON 格式无效")
        } else {
            let mut value = editor.request.original.clone();
            if let Some(tracks) = value.get_mut("tracks").and_then(Value::as_array_mut) {
                let mut index = 0;
                tracks.retain(|_| {
                    let selected = !editor.excluded.contains(&index);
                    index += 1;
                    selected
                });
            }
            Ok(value)
        };
        match value.and_then(|value| editor.request.submit(value)) {
            Ok(()) => {
                editor.error = None;
                editor.submitted = true;
            }
            Err(error) => editor.error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn run_output_review_view(
        &self,
        dialog: &RunDialog,
        editor: &OutputReviewEditor,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut view = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(section(format!(
                "确认「{}」的输出",
                editor.request.step.name
            )));
        if editor.submitted {
            return view.child(subtitle("正在继续执行…"));
        }
        view = view
            .when_some(editor.input.as_ref(), |view, input| {
                view.child(subtitle("编辑实际输出，提交后交给后续动作。"))
                    .child(TextInput::new(input).w_full())
            })
            .when_some(editor.error.clone(), |view, error| {
                view.child(subtitle(error).text_color(ui::tokens::danger()))
            });
        if editor.input.is_none()
            && let Some(tracks) = editor.request.original["tracks"].as_array()
        {
            let total = tracks.len();
            view = view
                .child(subtitle(format!(
                    "请选择交给后续动作的曲目 · 已选 {} / {total}",
                    total - editor.excluded.len()
                )))
                .child(div().flex().flex_wrap().gap_2().children(
                    [(true, "全选"), (false, "取消全选")].map(|(select, title)| {
                        ui::button(("review-tracks-select-all", usize::from(select)), title)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(editor) = this
                                    .workbench_run_dialog
                                    .as_mut()
                                    .and_then(|dialog| dialog.output_review.as_mut())
                                {
                                    editor.excluded = if select {
                                        HashSet::new()
                                    } else {
                                        (0..total).collect()
                                    };
                                }
                                cx.notify();
                            }))
                    }),
                ));
            for (index, track) in tracks.iter().take(dialog.row_limit).enumerate() {
                let title = track["title"].as_str().unwrap_or("未命名曲目");
                let artist = track["artist"].as_str().unwrap_or_default();
                view = view.child(
                    ui::check_toggle(
                        ("review-track", index),
                        format!("{}. {title} · {artist}", index + 1),
                        !editor.excluded.contains(&index),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(editor) = this
                            .workbench_run_dialog
                            .as_mut()
                            .and_then(|dialog| dialog.output_review.as_mut())
                            && !editor.excluded.insert(index)
                        {
                            editor.excluded.remove(&index);
                        }
                        cx.notify();
                    })),
                );
            }
            self.run_more(view, dialog, total, cx)
        } else {
            view
        }
    }

    fn run_input_view(&self, dialog: &RunDialog, cx: &mut Context<Self>) -> Div {
        let mut view = div().w_full().min_w_0().flex().flex_col().gap_3();
        if dialog.sample_action.is_none() {
            let scope = if !dialog.include_files || dialog.files.is_empty() {
                if dialog.flow.has_directory_snapshot() {
                    "从流程指定目录读取音频".into()
                } else {
                    "无工作文件".into()
                }
            } else {
                format!("已选 {} 个工作文件", dialog.files.len())
            };
            view = view.child(section("操作预览")).child(subtitle("提前校验输入参数、目标路径和文件冲突，避免误覆盖。直接执行也会先做同样的预检。"))
                .child(section("本次对象")).child(subtitle(scope));
            if dialog.flow.work_file_policy() == WorkFilePolicy::Optional
                && !dialog.files.is_empty()
            {
                let include = dialog.include_files;
                view = view.child(
                    ui::check_toggle("run-include-files", "使用工作文件", include).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                dialog.include_files = !include;
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
        }
        if !dialog.flow.runtime_inputs.is_empty() {
            view = view.child(section(if dialog.sample_action.is_some() {
                "样例参数"
            } else {
                "本次参数"
            }));
        }
        let revisions = self.workbench_action_revisions();
        let mut general_params = Vec::new();
        let mut advanced_params = Vec::new();
        for (index, param) in dialog.flow.runtime_inputs.iter().enumerate() {
            if super::is_advanced_input(param) {
                advanced_params.push((index, param));
            } else {
                general_params.push((index, param));
            }
        }
        let available_width = (self.workspace_width + self.sidebar_actual_width - 32.).min(780.)
            - 22.
            - ui::metrics::SCROLLBAR_GUTTER;
        let mut wide_inputs = std::collections::HashSet::new();
        if let Some(action) = &dialog.sample_action {
            let usage = super::action_source::script_input_usage(action);
            wide_inputs.extend(
                action
                    .inputs
                    .iter()
                    .filter(|input| usage.is_wide(&input.id))
                    .map(|input| input.id.as_str()),
            );
        } else {
            for step in &dialog.flow.steps {
                let bindings: Vec<_> = step
                    .parameters
                    .iter()
                    .filter_map(|(id, value)| {
                        super::draft::runtime_binding(value).map(|runtime_id| (id, runtime_id))
                    })
                    .collect();
                if !bindings.is_empty()
                    && let Some(action) = super::resolve_action(step, &revisions)
                {
                    let usage = super::action_source::script_input_usage(action);
                    wide_inputs.extend(
                        bindings
                            .into_iter()
                            .filter(|(id, _)| usage.is_wide(id))
                            .map(|(_, runtime_id)| runtime_id),
                    );
                }
            }
        }
        let render_params = |params: &[(usize, &ActionInput)], width, cx: &mut Context<Self>| {
            let (_, rows) = super::action_source::adaptive_layout(
                params
                    .iter()
                    .map(|(_, param)| (*param, wide_inputs.contains(param.id.as_str()))),
                width,
            );
            super::action_source::adaptive_rows(rows, |position| {
                let (index, param) = params[position];
                self.run_param_row(dialog, &revisions, index, param, cx)
                    .unwrap_or_else(|| div().into_any_element())
            })
        };
        if !general_params.is_empty() {
            view = view.child(section("一般配置")).children(render_params(
                &general_params,
                available_width,
                cx,
            ));
        }
        if !advanced_params.is_empty() {
            let mut adv_customized = 0usize;
            let mut adv_has_error = false;
            for (_, param) in &advanced_params {
                if let Some(field) = dialog.fields.get(&param.id) {
                    let raw = field.read(cx).value().to_string();
                    match super::run_input_value(dialog, param, &raw, &revisions) {
                        Ok(val) => {
                            if super::value_differs_from_default(param, val.as_ref()) {
                                adv_customized += 1;
                            }
                        }
                        Err(_) => {
                            adv_has_error = true;
                            adv_customized += 1;
                        }
                    }
                }
            }
            let expanded = dialog.show_advanced_inputs || adv_has_error;
            let summary = if expanded {
                format!("共 {} 项 · 点击收起", advanced_params.len())
            } else {
                format!("共 {} 项 · 默认值已生效", advanced_params.len())
            };
            let mut adv_body: Vec<AnyElement> = Vec::new();
            if expanded {
                adv_body.extend(render_params(&advanced_params, available_width - 24., cx));
                if adv_customized > 0 {
                    let reset_defaults: Vec<(String, String)> = advanced_params
                        .iter()
                        .map(|(_, param)| {
                            let text = super::action_input_default(param)
                                .as_ref()
                                .map(super::value_to_input_text)
                                .unwrap_or_default();
                            (param.id.clone(), text)
                        })
                        .collect();
                    adv_body.push(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .child(ui::button("run-advanced-reset", "恢复默认").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    if let Some(dialog) = this.workbench_run_dialog.as_ref() {
                                        for (id, default_text) in &reset_defaults {
                                            if let Some(field) = dialog.fields.get(id) {
                                                let text = default_text.clone();
                                                field.update(cx, |input, cx| {
                                                    input.set_value(text, window, cx)
                                                });
                                            }
                                        }
                                    }
                                    cx.notify();
                                }),
                            ))
                            .into_any_element(),
                    );
                }
            }
            view = view.child(ui::advanced_section(
                ui::advanced_toggle_row(
                    "run-advanced-toggle",
                    "高级配置",
                    summary,
                    adv_customized,
                    adv_has_error,
                    expanded,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                        dialog.show_advanced_inputs = !dialog.show_advanced_inputs;
                    }
                    cx.notify();
                })),
                expanded,
                adv_body,
            ));
        }
        view
    }

    fn run_param_row(
        &self,
        dialog: &RunDialog,
        revisions: &[CustomAction],
        index: usize,
        param: &ActionInput,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let field = dialog.fields.get(&param.id)?;
        let error =
            super::run_input_value(dialog, param, field.read(cx).value().as_ref(), revisions)
                .err()
                .map(|error| format!("{error:#}"));
        // validation_field adds a 1px border on errors. Keep the same inset in both states.
        let control = div()
            .w_full()
            .min_w_0()
            .when(error.is_none(), |slot| slot.p(px(1.)))
            .child(self.run_field(dialog, param, index, field, cx));
        Some(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    subtitle(format!(
                        "{}{}",
                        param.label,
                        if param.required { " *" } else { "" }
                    ))
                    .line_height(px(18.)),
                )
                .child(super::validation_field(control, error))
                .into_any_element(),
        )
    }

    fn run_field(
        &self,
        dialog: &RunDialog,
        param: &ActionInput,
        index: usize,
        field: &Entity<crate::WrappedInputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = field.read(cx).value().to_string();
        let field = field.clone();
        match param.kind {
            InputKind::Boolean => {
                let checked = current == "true";
                ui::check_toggle(
                    ("run-boolean", index),
                    if checked { "已开启" } else { "未开启" },
                    checked,
                )
                .h(px(ui::metrics::CONTROL_H))
                .on_click(move |_, window, cx| {
                    field.update(cx, |input, cx| {
                        input.set_value((!checked).to_string(), window, cx)
                    });
                })
                .into_any_element()
            }
            InputKind::Choice => {
                let options = super::choice_options::parse_choice_options(&param.choices);
                if options.len() <= 6 {
                    div()
                        .id(("run-choice-chips", index))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(options.into_iter().enumerate().map(|(choice_index, opt)| {
                            let field = field.clone();
                            let selected = current == opt.value;
                            ui::choice_chip(
                                ("run-choice-pill", index * 100 + choice_index),
                                opt.label.clone(),
                                selected,
                            )
                            .max_w_full()
                            .tooltip(ui::components::tooltip_badge(opt.label))
                            .h(px(ui::metrics::CONTROL_H))
                            .on_click(move |_, window, cx| {
                                field.update(cx, |input, cx| {
                                    input.set_value(opt.value.clone(), window, cx)
                                });
                            })
                        }))
                        .into_any_element()
                } else {
                    let id = param.id.clone();
                    let open = dialog.open_choice.as_ref() == Some(&id);
                    let mut dropdown = div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            ui::SelectButton::new(
                                ("run-select", index),
                                if current.is_empty() {
                                    "请选择…".to_string()
                                } else {
                                    super::choice_options::display_label_for_value(
                                        &param.choices,
                                        &current,
                                    )
                                },
                            )
                            .w_full()
                            .max_w_full()
                            .selected(open)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                        dialog.open_choice = (!open).then(|| id.clone());
                                    }
                                    cx.notify();
                                }),
                            ),
                        );
                    if open {
                        dropdown = dropdown.child(
                            div()
                                .id(("run-options", index))
                                .w_full()
                                .min_w_0()
                                .max_h(px(240.))
                                .overflow_y_scroll()
                                .p_2()
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .border_1()
                                .border_color(ui::tokens::border())
                                .bg(ui::tokens::subtle())
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children(options.into_iter().enumerate().map(
                                    |(choice_index, opt)| {
                                        let field = field.clone();
                                        ui::choice_chip(
                                            ("run-option", choice_index),
                                            opt.label.clone(),
                                            current == opt.value,
                                        )
                                        .max_w_full()
                                        .tooltip(ui::components::tooltip_badge(opt.label))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                field.update(cx, |input, cx| {
                                                    input.set_value(opt.value.clone(), window, cx)
                                                });
                                                if let Some(dialog) =
                                                    this.workbench_run_dialog.as_mut()
                                                {
                                                    dialog.open_choice = None;
                                                }
                                                cx.notify();
                                            }),
                                        )
                                    },
                                )),
                        );
                    }
                    dropdown.into_any_element()
                }
            }
            InputKind::MultiChoice => {
                let selected = selected_choices(&current);
                let options = super::choice_options::parse_choice_options(&param.choices);
                div()
                    .id(("run-many", index))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(options.into_iter().enumerate().map(|(choice_index, opt)| {
                        let field = field.clone();
                        let active = selected.contains(&opt.value);
                        ui::filter_chip(
                            ("run-many-value", index * 100 + choice_index),
                            opt.label,
                            active,
                        )
                        .max_w_full()
                        .line_height(px(18.))
                        .on_click(move |_, window, cx| {
                            let mut values = selected_choices(field.read(cx).value().as_str());
                            values.retain(|value| value != &opt.value);
                            if !active {
                                values.push(opt.value.clone());
                            }
                            field.update(cx, |input, cx| {
                                input.set_value(serde_json::json!(values).to_string(), window, cx)
                            });
                        })
                    }))
                    .into_any_element()
            }
            InputKind::File | InputKind::Folder => {
                let folder = param.kind == InputKind::Folder;
                let exts = param.choices.clone();
                let picker_field = field.clone();
                super::input_defaults::path_field(
                    &field,
                    ui::icon_button(
                        ("run-path", index),
                        if folder { "folder-open" } else { "file-input" },
                        if folder {
                            "选择目录"
                        } else {
                            "选择文件"
                        },
                    )
                    .when(index == 0, |button| {
                        button.children(ui::layout_probe("workbench-run-picker"))
                    })
                    .on_click(cx.listener(move |_, _, window, cx| {
                        Self::workbench_pick_parameter_path_ext(
                            picker_field.clone(),
                            folder,
                            &exts,
                            window,
                            cx,
                        )
                    })),
                )
                .when(index == 0, |row| {
                    row.relative()
                        .children(ui::layout_probe("workbench-run-path"))
                })
                .into_any_element()
            }
            InputKind::Text
            | InputKind::Number
            | InputKind::Url
            | InputKind::Json
            | InputKind::Arguments
            | InputKind::TrackList
            | InputKind::AudioFileList => ui::form_input(&field).w_full().into_any_element(),
        }
    }

    fn run_review_view(&self, dialog: &RunDialog, plan: &RunPlan, cx: &mut Context<Self>) -> Div {
        let blocked = plan.rows.iter().filter(|row| row.error.is_some()).count();
        let mut list = div().flex().flex_col().gap_2();
        if dialog.sample_action.is_none() && !plan.permissions.is_empty() {
            let high = plan.high_risk();
            list = list.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .border_1()
                    .border_color(if high {
                        ui::tokens::danger()
                    } else {
                        ui::tokens::border()
                    })
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .bg(ui::tokens::card())
                    .child(section("权限审查"))
                    .child(
                        div()
                            .id("run-permissions-list")
                            .max_h(px(220.))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(plan.permissions.iter().map(|permission| {
                                subtitle(format!(
                                    "{} · {}（{}）\n{}",
                                    permission.risk.label(),
                                    permission.step.name,
                                    permission.step.action_id,
                                    permission.detail
                                ))
                                .when(permission.risk == run_plan::Risk::High, |row| {
                                    row.text_color(ui::tokens::danger())
                                })
                            })),
                    )
                    .when(high && plan.executable(), |panel| {
                        let confirmed = dialog.permission_confirmed;
                        panel.child(
                            ui::check_toggle(
                                "run-permission-confirmed",
                                "我已核对上述权限并授权执行",
                                confirmed,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                        dialog.permission_confirmed = !confirmed;
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                    }),
            );
        }
        if dialog.sample_action.is_some() {
            list = list
                .child(section("样例输出（沙箱预览 · 模拟路径）"))
                .child(subtitle(
                    "沙箱模式不会真实写入磁盘或下载音频，以下路径与结果仅用于验证逻辑。",
                ));
        } else {
            list = list.child(section(format!(
                "{} 个对象 · {} 次文件操作",
                plan.files.len(),
                plan.operation_count
            )));
            if plan.download_stage.is_some() || !plan.pipeline_scripts.is_empty() {
                list = list.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded(px(ui::metrics::RADIUS_CONTROL))
                        .bg(ui::tokens::subtle())
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .child(subtitle(
                            "沙箱预检：下载与脚本步骤的路径为模拟估算，真实文件大小、实际交付档位与标签写入结果将在执行后报告。",
                        )),
                );
            }
            if blocked > 0 {
                list = list.child(
                    subtitle(format!("{blocked} 项需要处理")).text_color(ui::tokens::danger()),
                );
            }
            if plan.files_ignored > 0 {
                list = list.child(subtitle(format!(
                    "跳过 {} 个非音频文件",
                    plan.files_ignored
                )));
            }
            if let Some((path, total)) = &plan.snapshot {
                list = list.child(subtitle(format!(
                    "目录快照 · {total} 个音频文件 · {}",
                    path.display()
                )));
            }
            let playlist_title = plan
                .playlist_tracks
                .iter()
                .find_map(|track| track.playlist_title.as_deref())
                .filter(|title| !title.trim().is_empty());
            if !plan.playlist_tracks.is_empty() {
                let total = plan.playlist_tracks.len();
                let existing = plan.existing_tracks.len();
                let title_prefix = playlist_title
                    .map(|t| format!("歌单「{t}」· "))
                    .unwrap_or_default();
                let existing_suffix = if existing > 0 {
                    format!(" · 本地已存在 {existing} 首")
                } else {
                    String::new()
                };
                if plan.download_stage.is_some() {
                    list = list.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(subtitle(format!(
                                "{title_prefix}已选 {} / {total} 首{existing_suffix}",
                                total - plan.excluded_tracks.len()
                            )))
                            .child(ui::button("playlist-open-selection", "筛选歌曲").on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                        dialog.selecting_tracks = true;
                                        dialog.row_limit = 100;
                                    }
                                    cx.notify();
                                }),
                            )),
                    );
                } else {
                    list = list.child(subtitle(format!(
                        "{title_prefix}歌单解析 · 共 {total} 首曲目"
                    )));
                }
            }
            if let Some(stage) = &plan.download_stage {
                if !crate::plugins::has_music_search_plugin() {
                    list = list.child(
                        div()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                            .bg(ui::tokens::inset())
                            .border_1()
                            .border_color(ui::tokens::danger())
                            .child(
                                subtitle(
                                    "当前尚未启用任何音源插件（musicUrl），执行下载将全部失败。请先前往「设置 → 插件」导入并启用音源插件。",
                                )
                                .text_color(ui::tokens::danger()),
                            ),
                    );
                }
                let effective_dir = stage.effective_output_dir(playlist_title);
                let size_hint = stage
                    .size_policy
                    .as_ref()
                    .map(|p| {
                        format!(
                            " · 按大小选版 {:.0}±{:.0} MB（{}）",
                            p.target_bytes as f64 / (1024. * 1024.),
                            p.tolerance_bytes as f64 / (1024. * 1024.),
                            if p.skip_if_out_of_range {
                                "超范围跳过"
                            } else {
                                "保留最接近"
                            }
                        )
                    })
                    .unwrap_or_default();
                let parallel_hint = stage
                    .parallelism
                    .map(|n| format!(" · 并发 {n}"))
                    .unwrap_or_default();
                let m3u_hint = if stage.export_m3u8 {
                    " · 生成 M3U8"
                } else {
                    ""
                };
                list = list.child(subtitle(format!(
                    "批量下载 · 音质 {}{size_hint}{parallel_hint} · 归档：{} · {}{m3u_hint} · 保存至 {}",
                    stage.quality,
                    stage.folder_mode_label(),
                    if stage.skip_existing {
                        "跳过已存在"
                    } else {
                        "不跳过"
                    },
                    effective_dir.display()
                )));
            }
            if blocked == 0 && plan.operation_count == 0 {
                list = list.child(subtitle("没有需要写入的文件"));
            }
        }
        let show_details = dialog.show_steps;
        if !plan.files.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(subtitle("文件流转中间步骤"))
                    .child(
                        ui::icon_button_active(
                            "run-details",
                            if show_details {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            if show_details {
                                "收起中间步骤"
                            } else {
                                "展开中间步骤"
                            },
                            show_details,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                dialog.show_steps = !dialog.show_steps;
                            }
                            cx.notify();
                        })),
                    ),
            );
        }
        let files = if show_details {
            plan.files
                .iter()
                .map(|file| (&file.source, file))
                .collect::<HashMap<_, _>>()
        } else {
            HashMap::new()
        };
        let rows = if plan.download_stage.is_some() {
            &plan.rows[..plan.playlist_row_start.min(plan.rows.len())]
        } else {
            &plan.rows
        };
        for (index, row) in rows.iter().take(dialog.row_limit).enumerate() {
            let mut card = run_row(row, false);
            let mut actions = div().flex().gap_2();
            if let Some(detail) = row_error_details(row) {
                actions =
                    actions.child(copy_error_button(("run-preview-copy-error", index), detail));
            }
            if dialog.sample_action.is_none()
                && let Some(step) = row
                    .log
                    .iter()
                    .find_map(|entry| entry.step.as_ref().filter(|_| entry.failed))
            {
                let flow_id = dialog.flow.id.clone();
                let step_id = step.id.clone();
                actions = actions.child(
                    ui::icon_button(
                        ("run-preview-goto-step", index),
                        "crosshair",
                        "定位到出错步骤",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workbench_dismiss_run(cx);
                        this.open_workflow(&flow_id, window, cx);
                        this.workbench_focus_issue_step(&step_id, window, cx);
                    })),
                );
            }
            if row.error.is_some() {
                card = card.child(actions);
            }
            if let Some(file) = files.get(&row.source) {
                let mut previous = &file.source;
                for (name, operation) in &file.steps {
                    let text = if let Some(index) = operation {
                        let op = &file.operations[*index];
                        let kind = if !op.move_source {
                            "复制"
                        } else if previous.parent() == op.target.parent() {
                            "重命名"
                        } else {
                            "移动"
                        };
                        let text = format!(
                            "{name} · {kind}\n{} → {}",
                            previous.display(),
                            op.target.display()
                        );
                        previous = &op.target;
                        text
                    } else {
                        format!("{name} · 跳过，保留 {}", previous.display())
                    };
                    card = card.child(subtitle(text).pl_2());
                }
            }
            list = list.child(card);
        }
        self.run_more(list, dialog, rows.len(), cx)
    }

    fn run_playlist_selection(
        &self,
        dialog: &RunDialog,
        plan: &RunPlan,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = plan.playlist_tracks.len();
        let existing_count = plan.existing_tracks.len();
        let query = dialog
            .track_filter_input
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let matching_indices: Vec<usize> = plan
            .playlist_tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| {
                query.is_empty()
                    || track.title.to_lowercase().contains(&query)
                    || track.artist.to_lowercase().contains(&query)
                    || track.album.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        let matched_count = matching_indices.len();
        let playlist_title = plan
            .playlist_tracks
            .iter()
            .find_map(|track| track.playlist_title.as_deref())
            .filter(|title| !title.trim().is_empty());
        let mut toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(subtitle(if query.is_empty() {
                format!("已选 {} / {total} 首", total - plan.excluded_tracks.len())
            } else {
                format!(
                    "已选 {} / {total} 首（匹配 {matched_count} 首）",
                    total - plan.excluded_tracks.len()
                )
            }));
        let mut sel_actions = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                ui::icon_button("playlist-select-all", "list-checks", "全选").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(plan) = this
                            .workbench_run_dialog
                            .as_mut()
                            .and_then(|dialog| dialog.plan.as_mut())
                        {
                            plan.excluded_tracks.clear();
                        }
                        cx.notify();
                    }),
                ),
            )
            .child(
                ui::icon_button("playlist-select-none", "square", "取消全选").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(plan) = this
                            .workbench_run_dialog
                            .as_mut()
                            .and_then(|dialog| dialog.plan.as_mut())
                        {
                            plan.excluded_tracks = (0..plan.playlist_tracks.len()).collect();
                        }
                        cx.notify();
                    }),
                ),
            )
            .child(
                ui::icon_button("playlist-invert-selection", "arrow-down-up", "反选").on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(plan) = this
                            .workbench_run_dialog
                            .as_mut()
                            .and_then(|dialog| dialog.plan.as_mut())
                        {
                            let total = plan.playlist_tracks.len();
                            let next: HashSet<usize> = (0..total)
                                .filter(|index| !plan.excluded_tracks.contains(index))
                                .collect();
                            plan.excluded_tracks = next;
                        }
                        cx.notify();
                    }),
                ),
            );
        if existing_count > 0 {
            sel_actions = sel_actions.child(
                ui::icon_button(
                    "playlist-skip-existing",
                    "ban",
                    format!("跳过本地已存在 ({existing_count})"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(plan) = this
                        .workbench_run_dialog
                        .as_mut()
                        .and_then(|dialog| dialog.plan.as_mut())
                    {
                        for &idx in &plan.existing_tracks {
                            plan.excluded_tracks.insert(idx);
                        }
                    }
                    cx.notify();
                })),
            );
        }
        toolbar = toolbar.w_full().justify_between().child(sel_actions);
        let mut list = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section(
                playlist_title
                    .map(|t| format!("筛选歌曲 · {t}"))
                    .unwrap_or_else(|| "筛选歌曲".into()),
            ))
            .when_some(dialog.track_filter_input.as_ref(), |box_div, input| {
                box_div.child(ui::form_input(input).w_full())
            })
            .child(toolbar);
        if matching_indices.is_empty() {
            list = list.child(subtitle("没有匹配当前关键词的曲目。"));
        }
        for index in matching_indices.iter().copied().take(dialog.row_limit) {
            let track = &plan.playlist_tracks[index];
            let checked = !plan.excluded_tracks.contains(&index);
            let exists_locally = plan.existing_tracks.contains(&index);
            let mut meta_parts = Vec::new();
            if !track.artist.trim().is_empty() {
                meta_parts.push(track.artist.clone());
            }
            if !track.album.trim().is_empty() {
                meta_parts.push(track.album.clone());
            }
            if let Some(secs) = track.duration_seconds.filter(|&s| s > 0) {
                meta_parts.push(format!("{:02}:{:02}", secs / 60, secs % 60));
            }
            let title_line = format!("{}. {}", index + 1, track.title);
            let meta_line = meta_parts.join(" · ");
            list = list.child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        ui::check_toggle(("playlist-track", index), "下载", checked).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(plan) = this
                                    .workbench_run_dialog
                                    .as_mut()
                                    .and_then(|dialog| dialog.plan.as_mut())
                                {
                                    if checked {
                                        plan.excluded_tracks.insert(index);
                                    } else {
                                        plan.excluded_tracks.remove(&index);
                                    }
                                }
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(subtitle(title_line).text_color(ui::tokens::text()))
                                    .when(!meta_line.is_empty(), |row| {
                                        row.child(subtitle(meta_line))
                                    })
                                    .when(exists_locally, |row| {
                                        row.child(
                                            div()
                                                .px_2()
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(ui::tokens::subtle())
                                                .text_size(px(11.))
                                                .text_color(ui::tokens::accent())
                                                .child("本地已存在"),
                                        )
                                    }),
                            )
                            .children(
                                plan.rows
                                    .get(plan.playlist_row_start + index)
                                    .and_then(|row| row.target.as_ref())
                                    .map(|path| {
                                        subtitle(path.display().to_string())
                                            .text_color(ui::tokens::text_tertiary())
                                    }),
                            ),
                    ),
            );
        }
        self.run_more(list, dialog, matched_count, cx)
    }

    fn run_result_view(
        &self,
        dialog: &RunDialog,
        report: &ExecutionReport,
        cx: &mut Context<Self>,
    ) -> Div {
        let failed_rows = report.rows.iter().filter(|row| row.error.is_some()).count();
        let succeeded_rows = report.rows.len().saturating_sub(failed_rows);
        let mut action_bar = div().flex().items_center().gap_1();
        if !report.failed_track_indices.is_empty() && dialog.retry_plan.is_some() {
            action_bar = action_bar.child(
                ui::icon_button(
                    "run-retry-failed-tracks",
                    "refresh-cw",
                    format!("重试失败曲目 ({})", report.failed_track_indices.len()),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.workbench_retry_failed_tracks(window, cx);
                })),
            );
        }
        if report.failed > 0 {
            let has_ai = self.has_ai_configured();
            let diag_flow_id = dialog.flow.id.clone();
            let diag_flow_name = dialog.flow.name.clone();
            let diag_entries = report.log_entries();
            action_bar = action_bar.child(
                ui::icon_button(
                    "run-ai-diagnose",
                    "sparkles",
                    if has_ai {
                        "AI 自动诊断与修复"
                    } else {
                        "复制 AI 修复提示词"
                    },
                )
                .on_click(cx.listener({
                    let diag_flow_id = diag_flow_id.clone();
                    let diag_flow_name = diag_flow_name.clone();
                    let diag_entries = diag_entries.clone();
                    move |this, _, window, cx| {
                        this.workbench_diagnose_failure(
                            &diag_flow_id,
                            &diag_flow_name,
                            None,
                            &diag_entries,
                            false,
                            window,
                            cx,
                        );
                    }
                })),
            );
            if has_ai {
                action_bar = action_bar.child(
                    ui::icon_button("run-copy-ai-prompt", "file-text", "复制外部 AI 修复提示词")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.workbench_diagnose_failure(
                                &diag_flow_id,
                                &diag_flow_name,
                                None,
                                &diag_entries,
                                true,
                                window,
                                cx,
                            );
                        })),
                );
            }
        }
        if !report.failed_tracks_text.is_empty() {
            let failed_list = report.failed_tracks_text.join("\n");
            action_bar = action_bar.child(
                ui::icon_button(
                    "run-copy-failed-tracks",
                    "copy",
                    format!("复制失败曲目清单 ({})", report.failed_tracks_text.len()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(failed_list.clone()));
                    this.show_toast("已复制失败曲目清单", false, cx);
                })),
            );
        }
        if let Some(dir) = report.output_dir.clone() {
            action_bar = action_bar.child(
                ui::icon_button("run-open-output-dir", "folder-open", "打开保存目录").on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Err(error) = crate::file_actions::open_directory(&dir) {
                            this.show_toast(&format!("无法打开保存目录：{error:#}"), true, cx);
                        }
                    }),
                ),
            );
        }
        let has_actions = report.failed > 0
            || (!report.failed_track_indices.is_empty() && dialog.retry_plan.is_some())
            || !report.failed_tracks_text.is_empty()
            || report.output_dir.is_some();
        let mut view = div().flex().flex_col().gap_2().child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(section(format!(
                    "完成 {} · 跳过 {} · 失败 {}",
                    report.succeeded, report.skipped, report.failed
                )))
                .when(has_actions, |header| header.child(action_bar)),
        );
        if let Some(error) = &report.log_error {
            view = view.child(subtitle(error.clone()).text_color(ui::tokens::danger()));
        }
        if !report.rows.is_empty() {
            let current_filter = dialog.result_filter;
            view = view.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(
                        [
                            (
                                ResultRowFilter::All,
                                format!("全部 ({})", report.rows.len()),
                            ),
                            (ResultRowFilter::Failed, format!("仅失败 ({failed_rows})")),
                            (
                                ResultRowFilter::Succeeded,
                                format!("仅成功 ({succeeded_rows})"),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (filter, label))| {
                            ui::filter_chip(
                                ("run-result-filter", idx),
                                label,
                                current_filter == filter,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                        dialog.result_filter = filter;
                                        dialog.row_limit = 100;
                                    }
                                    cx.notify();
                                },
                            ))
                        }),
                    ),
            );
        }
        view = view.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(subtitle("执行日志与报错明细"))
                .child(
                    ui::icon_button_active(
                        "run-toggle-log",
                        if dialog.show_log {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        if dialog.show_log {
                            "收起执行日志与报错"
                        } else {
                            "展开执行日志与报错"
                        },
                        dialog.show_log,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                            dialog.show_log = !dialog.show_log;
                            cx.notify();
                        }
                    })),
                ),
        );
        if dialog.show_log {
            view = view.child(self.run_log_panel(
                ("run-result-log", 0),
                &dialog.flow.id,
                &report.log_entries(),
                cx,
            ));
        }
        let filtered_rows: Vec<&PreviewRow> = report
            .rows
            .iter()
            .filter(|row| row.error.is_some())
            .chain(report.rows.iter().filter(|row| row.error.is_none()))
            .filter(|row| match dialog.result_filter {
                ResultRowFilter::All => true,
                ResultRowFilter::Failed => row.error.is_some(),
                ResultRowFilter::Succeeded => row.error.is_none(),
            })
            .collect();
        for (index, row) in filtered_rows
            .iter()
            .copied()
            .take(dialog.row_limit)
            .enumerate()
        {
            view = view.child(run_row(row, true).when_some(
                row_error_details(row),
                |card, detail| {
                    card.child(copy_error_button(("run-result-copy-error", index), detail))
                },
            ));
        }
        self.run_more(view, dialog, filtered_rows.len(), cx)
    }

    pub(super) fn run_log_panel(
        &self,
        id: (&'static str, usize),
        workflow_id: &str,
        entries: &[run_plan::RunLogEntry],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let errors = entries
            .iter()
            .filter(|entry| entry.failed)
            .map(run_plan::RunLogEntry::detail)
            .collect::<Vec<_>>()
            .join("\n\n");
        let flow = self
            .workbench_state
            .workflows
            .iter()
            .find(|flow| flow.id == workflow_id);
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .bg(ui::tokens::inset())
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(section("执行日志与报错"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(!errors.is_empty(), |actions| {
                                let has_ai = self.has_ai_configured();
                                let diag_flow_id = workflow_id.to_owned();
                                let diag_flow_name = flow
                                    .map(|f| f.name.clone())
                                    .unwrap_or_else(|| workflow_id.to_owned());
                                let diag_entries = entries.to_vec();
                                actions
                                    .child(
                                        ui::icon_button(
                                            ("run-log-ai-diagnose", id.1),
                                            "sparkles",
                                            if has_ai {
                                                "AI 自动诊断与修复"
                                            } else {
                                                "复制 AI 修复提示词"
                                            },
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.workbench_diagnose_failure(
                                                    &diag_flow_id,
                                                    &diag_flow_name,
                                                    None,
                                                    &diag_entries,
                                                    false,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        ui::icon_button("run-log-copy", "copy", "一键复制报错详情")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    errors.clone(),
                                                ));
                                                this.show_toast("已复制报错详情", false, cx);
                                            })),
                                    )
                            })
                            .child(
                                ui::icon_button(
                                    "run-log-open-dir",
                                    "folder-open",
                                    "打开日志所在目录",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let path = run_plan::run_log_path();
                                        let result = if path.is_file() {
                                            crate::file_actions::reveal(&path)
                                        } else if let Some(directory) = path.parent() {
                                            let _ = std::fs::create_dir_all(directory);
                                            crate::file_actions::open_directory(directory)
                                        } else {
                                            Err(anyhow::anyhow!("无法确定日志目录"))
                                        };
                                        if let Err(error) = result {
                                            this.show_toast(
                                                &format!("无法打开日志目录：{error:#}"),
                                                true,
                                                cx,
                                            );
                                        }
                                    },
                                )),
                            )
                            .child(
                                ui::icon_button("run-log-open-file", "file-text", "打开日志文件")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let path = run_plan::run_log_path();
                                        if !path.is_file() {
                                            if let Some(parent) = path.parent() {
                                                let _ = std::fs::create_dir_all(parent);
                                            }
                                            let _ = std::fs::OpenOptions::new()
                                                .create(true)
                                                .append(true)
                                                .open(&path);
                                        }
                                        if let Err(error) = crate::file_actions::open(&path) {
                                            this.show_toast(
                                                &format!("无法打开日志文件：{error:#}"),
                                                true,
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                    ),
            )
            .when(entries.is_empty(), |panel| {
                panel.child(subtitle("这次运行没有步骤日志或报错详情。"))
            })
            .when(!entries.is_empty(), |panel| {
                panel
                    .child(
                        div()
                            .id("run-log-scroll")
                            .max_h(px(240.))
                            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(
                                entries
                                    .iter()
                                    .filter(|entry| entry.failed)
                                    .chain(entries.iter().filter(|entry| !entry.failed))
                                    .take(self.workbench_ui.run_log_limit)
                                    .enumerate()
                                    .map(|(index, entry)| {
                                        let available_step = entry
                                            .step
                                            .as_ref()
                                            .filter(|step| {
                                                entry.failed
                                                    && flow.is_some_and(|flow| {
                                                        flow.steps
                                                            .iter()
                                                            .any(|current| current.id == step.id)
                                                    })
                                            })
                                            .map(|step| step.id.clone());
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .border_t_1()
                                            .border_color(ui::tokens::border_soft())
                                            .pt_2()
                                            .child(subtitle(entry.detail()).text_color(
                                                if entry.failed {
                                                    ui::tokens::danger()
                                                } else {
                                                    ui::tokens::text_secondary()
                                                },
                                            ))
                                            .when(entry.failed, |row| {
                                                row.child(copy_error_button(
                                                    ("run-log-copy-error", index),
                                                    entry.detail(),
                                                ))
                                            })
                                            .when_some(available_step, |row, step_id| {
                                                let flow_id = workflow_id.to_owned();
                                                row.child(
                                                    ui::icon_button(
                                                        ("run-log-goto-step", index),
                                                        "crosshair",
                                                        "定位到出错步骤",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.workbench_dismiss_run(cx);
                                                            this.open_workflow(
                                                                &flow_id, window, cx,
                                                            );
                                                            this.workbench_focus_issue_step(
                                                                &step_id, window, cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                    }),
                            ),
                    )
                    .when(entries.len() > self.workbench_ui.run_log_limit, |panel| {
                        panel.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(subtitle(format!(
                                    "已显示 {} / {} 条日志",
                                    self.workbench_ui.run_log_limit,
                                    entries.len()
                                )))
                                .child(
                                    ui::icon_button(
                                        "run-log-more",
                                        "ellipsis",
                                        format!(
                                            "加载更多日志（当前 {} / {}）",
                                            self.workbench_ui.run_log_limit,
                                            entries.len()
                                        ),
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.workbench_ui.run_log_limit += 100;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    })
            })
    }

    fn run_more(&self, view: Div, dialog: &RunDialog, total: usize, cx: &mut Context<Self>) -> Div {
        view.when(dialog.row_limit < total, |list| {
            list.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(subtitle(format!(
                        "已显示 {} / {total} 项文件",
                        dialog.row_limit
                    )))
                    .child(
                        ui::icon_button(
                            "run-show-more",
                            "ellipsis",
                            format!("加载更多文件（当前 {} / {total}）", dialog.row_limit),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(dialog) = this.workbench_run_dialog.as_mut() {
                                dialog.row_limit += 100;
                            }
                            cx.notify();
                        })),
                    ),
            )
        })
    }
}

fn run_row(row: &PreviewRow, finished: bool) -> Div {
    let mut card = div()
        .w_full()
        .border_b_1()
        .border_color(ui::tokens::border_soft())
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(section(file_name(&row.source)));
    if !row.source.as_os_str().is_empty() {
        card = card.child(subtitle(row.source.to_string_lossy().into_owned()));
    }
    if let Some(error) = &row.error {
        return card.child(subtitle(error.clone()).text_color(ui::tokens::danger()));
    }
    if let Some(target) = &row.target {
        card = if target == &row.source {
            card.child(subtitle("跳过 · 无变更"))
        } else {
            card.child(subtitle(format!(
                "{} {}",
                if finished { "已写入" } else { "目标" },
                target.display()
            )))
        };
    }
    card
}

#[cfg(test)]
mod tests {
    use super::{PreviewRow, file_name, row_error_details};
    use crate::workbench::run_plan::RunLogEntry;
    use std::path::{Path, PathBuf};

    fn sample_row(source: &str, error: Option<&str>, log: Vec<RunLogEntry>) -> PreviewRow {
        PreviewRow {
            source: PathBuf::from(source),
            target: None,
            error: error.map(str::to_owned),
            log,
        }
    }

    #[test]
    fn row_error_details_collects_failed_entries_and_falls_back() {
        let ok_row = sample_row("C:/music/ok.flac", None, Vec::new());
        assert!(row_error_details(&ok_row).is_none());

        let fallback_row = sample_row(
            "C:/music/fallback.flac",
            Some("目标已存在"),
            vec![RunLogEntry {
                step: None,
                path: PathBuf::from("C:/music/fallback.flac"),
                message: "检查通过".into(),
                failed: false,
            }],
        );
        let fallback = row_error_details(&fallback_row).expect("fallback error");
        assert!(fallback.contains("fallback.flac"));
        assert!(fallback.contains("目标已存在"));

        let detailed_row = sample_row(
            "C:/music/fail.flac",
            Some("步骤失败"),
            vec![
                RunLogEntry {
                    step: None,
                    path: PathBuf::from("C:/music/fail.flac"),
                    message: "跳过重命名".into(),
                    failed: false,
                },
                RunLogEntry {
                    step: None,
                    path: PathBuf::from("C:/music/fail.flac"),
                    message: "Access denied".into(),
                    failed: true,
                },
            ],
        );
        let detail = row_error_details(&detailed_row).expect("detailed error");
        assert!(detail.contains("Access denied"));
        assert!(detail.contains("fail.flac"));
        assert!(!detail.contains("跳过重命名"));
    }

    #[test]
    fn file_name_returns_terminal_segment_or_fallback() {
        assert_eq!(file_name(Path::new("C:/music/song.flac")), "song.flac");
        assert_eq!(file_name(Path::new("")), "流程检查");
    }
}
