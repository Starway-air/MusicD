use super::*;
use crate::MusicDesk;
use gpui_component::{Selectable, input::TextInput};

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
            body = body.child(subtitle(error.clone()).text_color(ui::tokens::danger()));
        }
        body = if dialog.busy {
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
                        .bg(ui::tokens::raised())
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
            body.child(self.run_review_view(dialog, plan, cx))
        } else {
            body.child(self.run_input_view(dialog, cx))
        };
        let can_run = !sample
            && !dialog.busy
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
        if !dialog.busy && dialog.report.is_none() {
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
                                        button.on_click(cx.listener(|this, _, _, cx| {
                                            this.workbench_execute_from_dialog(cx)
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
                            cx.listener(|this, _, _, cx| this.workbench_execute_from_dialog(cx)),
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
                div().flex_1().min_w_0().child(section(
                    dialog
                        .sample_action
                        .as_ref()
                        .map(|action| action.name.clone())
                        .unwrap_or_else(|| dialog.flow.name.clone()),
                )),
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
                div().w_full().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .id(("run-view-scroll", stage))
                        .size_full()
                        .scrollable(ScrollbarAxis::Vertical)
                        .child(div().w_full().pl_4().pr(px(24.)).py_4().child(body)),
                ),
            )
            .child(footer);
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

    fn run_input_view(&self, dialog: &RunDialog, cx: &mut Context<Self>) -> Div {
        let mut view = div().flex().flex_col().gap_3();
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
        for (index, param) in dialog.flow.runtime_inputs.iter().enumerate() {
            if let Some(field) = dialog.fields.get(&param.id) {
                let error = super::run_input_value(
                    dialog,
                    param,
                    field.read(cx).value().as_ref(),
                    &revisions,
                )
                .err()
                .map(|error| format!("{error:#}"));
                view = view.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(subtitle(format!(
                            "{}{}",
                            param.label,
                            if param.required { " *" } else { "" }
                        )))
                        .child(super::validation_field(
                            self.run_field(dialog, param, index, field, cx),
                            error,
                        )),
                );
            }
        }
        view
    }

    fn run_field(
        &self,
        dialog: &RunDialog,
        param: &ActionInput,
        index: usize,
        field: &Entity<InputState>,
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
                .on_click(move |_, window, cx| {
                    field.update(cx, |input, cx| {
                        input.set_value((!checked).to_string(), window, cx)
                    });
                })
                .into_any_element()
            }
            InputKind::Choice => {
                if param.choices.len() <= 6 {
                    div()
                        .id(("run-choice-chips", index))
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(param.choices.iter().cloned().enumerate().map(
                            |(choice_index, choice)| {
                                let field = field.clone();
                                let selected = current == choice;
                                ui::choice_chip(
                                    ("run-choice-pill", index * 100 + choice_index),
                                    choice.clone(),
                                    selected,
                                )
                                .on_click(move |_, window, cx| {
                                    field.update(cx, |input, cx| {
                                        input.set_value(choice.clone(), window, cx)
                                    });
                                })
                            },
                        ))
                        .into_any_element()
                } else {
                    let id = param.id.clone();
                    let open = dialog.open_choice.as_ref() == Some(&id);
                    let mut dropdown = div().flex().flex_col().gap(px(6.)).child(
                        ui::SelectButton::new(
                            ("run-select", index),
                            if current.is_empty() {
                                "请选择…".to_string()
                            } else {
                                current.clone()
                            },
                        )
                        .w_full()
                        .selected(open)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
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
                                .p_2()
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .border_1()
                                .border_color(ui::tokens::border())
                                .bg(ui::tokens::subtle())
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children(param.choices.iter().cloned().enumerate().map(
                                    |(choice_index, choice)| {
                                        let field = field.clone();
                                        ui::choice_chip(
                                            ("run-option", choice_index),
                                            choice.clone(),
                                            current == choice,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                field.update(cx, |input, cx| {
                                                    input.set_value(choice.clone(), window, cx)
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
                div()
                    .id(("run-many", index))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(param.choices.iter().cloned().enumerate().map(
                        |(choice_index, choice)| {
                            let field = field.clone();
                            let active = selected.contains(&choice);
                            ui::filter_chip(
                                ("run-many-value", index * 100 + choice_index),
                                choice.clone(),
                                active,
                            )
                            .on_click(move |_, window, cx| {
                                let mut values = selected_choices(field.read(cx).value().as_str());
                                values.retain(|value| value != &choice);
                                if !active {
                                    values.push(choice.clone());
                                }
                                field.update(cx, |input, cx| {
                                    input.set_value(
                                        serde_json::json!(values).to_string(),
                                        window,
                                        cx,
                                    )
                                });
                            })
                        },
                    ))
                    .into_any_element()
            }
            InputKind::File | InputKind::Folder => {
                let folder = param.kind == InputKind::Folder;
                let exts = param.choices.clone();
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(TextInput::new(&field).flex_1().min_w_0())
                    .child(
                        ui::icon_button(
                            ("run-path", index),
                            if folder { "folder-open" } else { "file-input" },
                            if folder {
                                "选择目录"
                            } else {
                                "选择文件"
                            },
                        )
                        .on_click(cx.listener(move |_, _, window, cx| {
                            Self::workbench_pick_parameter_path_ext(
                                field.clone(),
                                folder,
                                &exts,
                                window,
                                cx,
                            )
                        })),
                    )
                    .into_any_element()
            }
            InputKind::Text
            | InputKind::Number
            | InputKind::Url
            | InputKind::Json
            | InputKind::Arguments
            | InputKind::TrackList
            | InputKind::AudioFileList => TextInput::new(&field).w_full().into_any_element(),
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
                    .bg(ui::tokens::raised())
                    .child(section("权限审查"))
                    .child(
                        div()
                            .id("run-permissions-list")
                            .max_h(px(220.))
                            .overflow_y_scroll()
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
            if !plan.playlist_tracks.is_empty() {
                list = list.child(subtitle(format!(
                    "歌单解析 · 共 {} 首曲目",
                    plan.playlist_tracks.len()
                )));
            }
            if let Some(stage) = &plan.download_stage {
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
                list = list.child(subtitle(format!(
                    "批量下载 · 音质 {}{size_hint}{parallel_hint} · {} · 保存至 {}",
                    stage.quality,
                    if stage.skip_existing {
                        "跳过已存在"
                    } else {
                        "不跳过"
                    },
                    stage.output_dir.display()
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
        for (index, row) in plan.rows.iter().take(dialog.row_limit).enumerate() {
            let mut card = run_row(row, false);
            if dialog.sample_action.is_none()
                && let Some(step) = row
                    .log
                    .iter()
                    .find_map(|entry| entry.step.as_ref().filter(|_| entry.failed))
            {
                let flow_id = dialog.flow.id.clone();
                let step_id = step.id.clone();
                card = card.child(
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
        self.run_more(list, dialog, plan.rows.len(), cx)
    }

    fn run_result_view(
        &self,
        dialog: &RunDialog,
        report: &ExecutionReport,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut view = div().flex().flex_col().gap_2().child(section(format!(
            "完成 {} · 跳过 {} · 失败 {}",
            report.succeeded, report.skipped, report.failed
        )));
        if let Some(error) = &report.log_error {
            view = view.child(subtitle(error.clone()).text_color(ui::tokens::danger()));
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
        for row in report
            .rows
            .iter()
            .filter(|row| row.error.is_some())
            .chain(report.rows.iter().filter(|row| row.error.is_none()))
            .take(dialog.row_limit)
        {
            view = view.child(run_row(row, true));
        }
        self.run_more(view, dialog, report.rows.len(), cx)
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
                                actions.child(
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
                            .overflow_y_scroll()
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
