//! TTML visual structure/ruby and sample-clock calibration views.
use crate::workspace::{label, line, surface};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
/// Small caps-style section label used inside tool dialogs.
fn calibration_section(text: &'static str) -> gpui::Div {
    gpui::div()
        .mt(gpui::px(6.))
        .text_size(gpui::px(11.))
        .line_height(gpui::px(16.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(crate::ui::tokens::text_tertiary())
        .child(text)
}
impl MusicDesk {
    pub(crate) fn lyric_structure_select(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.lyric_document.render(lyrics::Output::Ttml);
        if let Ok(entries) = ttml_editor::entries(&source)
            && let Some(entry) = entries.get(index.min(entries.len().saturating_sub(1)))
        {
            self.lyric_structure_node = entry.id;
            for (input, value) in self.lyric_structure_inputs.iter().zip(&entry.fields) {
                input.update(cx, |s, cx| s.set_value(value.clone(), window, cx));
            }
        }
        cx.notify();
    }
    /// Restores the structure selection after a reparse using the node identity
    /// captured before the edit: exact key first, structural path second.
    fn lyric_structure_reselect(
        &mut self,
        anchor: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.lyric_document.render(lyrics::Output::Ttml);
        let Ok(entries) = ttml_editor::entries(&source) else {
            return;
        };
        let index = anchor
            .as_ref()
            .and_then(|(key, path)| {
                entries
                    .iter()
                    .find(|entry| entry.key == *key)
                    .or_else(|| entries.iter().find(|entry| entry.path == *path))
                    .map(|entry| entry.id)
            })
            .unwrap_or_else(|| {
                self.lyric_structure_node
                    .min(entries.len().saturating_sub(1))
            });
        self.lyric_structure_select(index, window, cx);
    }
    pub(crate) fn flush_lyric_structure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let source = self.lyric_document.render(lyrics::Output::Ttml);
        let fields =
            std::array::from_fn(|i| self.lyric_structure_inputs[i].read(cx).value().to_string());
        if let Ok(entries) = ttml_editor::entries(&source)
            && entries
                .get(self.lyric_structure_node)
                .is_none_or(|e| e.fields == fields)
        {
            return true;
        }
        let anchor = ttml_editor::entries(&source).ok().and_then(|entries| {
            entries
                .get(self.lyric_structure_node)
                .map(|entry| (entry.key.clone(), entry.path.clone()))
        });
        match ttml_editor::apply(&source, self.lyric_structure_node, &fields) {
            Ok(text) => {
                self.lyric_document = lyrics::Document::parse(&text);
                self.replace_lyric_source(text, window, cx);
                self.lyric_structure_reselect(anchor, window, cx);
                self.status = "分组与注音草稿已更新".into();
                cx.notify();
                true
            }
            Err(e) => {
                self.status = format!("结构修改未应用：{e}");
                cx.notify();
                false
            }
        }
    }
    pub(crate) fn lyric_structure_action(
        &mut self,
        action: ttml_editor::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush_lyric_structure(window, cx) {
            return;
        }
        let source = self.lyric_document.render(lyrics::Output::Ttml);
        let anchor = ttml_editor::entries(&source).ok().and_then(|entries| {
            entries
                .get(self.lyric_structure_node)
                .map(|entry| (entry.key.clone(), entry.path.clone()))
        });
        match ttml_editor::action(&source, self.lyric_structure_node, action) {
            Ok(text) => {
                self.lyric_document = lyrics::Document::parse(&text);
                self.replace_lyric_source(text, window, cx);
                self.lyric_structure_reselect(anchor, window, cx);
                self.status = "结构草稿已更新，可撤销后重做".into();
            }
            Err(e) => self.status = e.to_string(),
        }
        cx.notify();
    }
    pub(crate) fn render_lyric_structure(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = ttml_editor::entries(&self.lyric_document.render(lyrics::Output::Ttml))
            .unwrap_or_default();
        let narrow = self.workspace_width < 640.;
        let indent = if narrow { 8 } else { 14 };
        let entity = cx.entity();
        let list = uniform_list("ttml-tree", entries.len(), move |range, _, cx| {
            entity.update(cx, |this, cx| {
                range
                    .filter_map(|i| entries.get(i))
                    .map(|e| {
                        let index = e.id;
                        let selected = index == this.lyric_structure_node;
                        let timing = if e.fields[1].is_empty() {
                            e.fields[0].clone()
                        } else {
                            format!("{} – {}", e.fields[0], e.fields[1])
                        };
                        let meta = [e.fields[2].as_str(), e.fields[3].as_str()]
                            .into_iter()
                            .filter(|value| !value.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        div()
                            .id(("ttml-node", index))
                            .relative()
                            .w_full()
                            .min_w_0()
                            .h(px(40.))
                            .pl(px(10. + (e.depth.min(7) * indent) as f32))
                            .pr(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .border_b_1()
                            .border_color(line())
                            .cursor_pointer()
                            .when(selected, |d| d.bg(ui::tokens::accent_soft()))
                            .hover(|d| d.bg(ui::tokens::subtle()))
                            .child(ui::icon(
                                if e.kind == "div" {
                                    "folder-open"
                                } else if e.ruby {
                                    "whole-word"
                                } else {
                                    "audio-lines"
                                },
                                14.,
                                if selected {
                                    ui::tokens::accent()
                                } else {
                                    ui::tokens::text_tertiary()
                                },
                            ))
                            .child(
                                div()
                                    .flex_none()
                                    .h(px(18.))
                                    .px(px(6.))
                                    .rounded(px(6.))
                                    .bg(if selected {
                                        ui::tokens::raised()
                                    } else {
                                        ui::tokens::inset()
                                    })
                                    .text_size(px(11.))
                                    .line_height(px(18.))
                                    .text_color(ui::tokens::text_secondary())
                                    .child(if e.ruby {
                                        "注音".to_owned()
                                    } else {
                                        e.kind.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(px(if narrow { 80. } else { 150. }))
                                    .truncate()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(ui::tokens::text_tertiary())
                                    .child(meta),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(40.))
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .children(ui::layout_probe("ttml-tree-row-content"))
                                    .when(e.ruby, |d| {
                                        d.when(e.fields[5] != "after", |d| {
                                            d.child(
                                                label(e.fields[7].clone())
                                                    .w_full()
                                                    .text_center()
                                                    .truncate()
                                                    .text_size(px(11.)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .w_full()
                                                .truncate()
                                                .text_center()
                                                .child(e.fields[6].clone()),
                                        )
                                        .when(
                                            e.fields[5] == "after",
                                            |d| {
                                                d.child(
                                                    label(e.fields[7].clone())
                                                        .w_full()
                                                        .text_center()
                                                        .truncate()
                                                        .text_size(px(11.)),
                                                )
                                            },
                                        )
                                    })
                                    .when(!e.ruby, |d| {
                                        d.child(
                                            div()
                                                .w_full()
                                                .truncate()
                                                .text_center()
                                                .child(e.text.clone()),
                                        )
                                        .when(
                                            !e.fields[4].is_empty(),
                                            |d| {
                                                d.child(
                                                    label(e.fields[4].clone())
                                                        .w_full()
                                                        .text_center()
                                                        .truncate()
                                                        .text_size(px(11.)),
                                                )
                                            },
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .flex_none()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(ui::tokens::text_tertiary())
                                    .text_right()
                                    .truncate()
                                    .child(timing),
                            )
                            .children(ui::layout_probe("ttml-tree-row"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.flush_lyric_structure(window, cx) {
                                    this.lyric_structure_select(index, window, cx);
                                }
                            }))
                            .into_any_element()
                    })
                    .collect()
            })
        })
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
        .size_full()
        .track_scroll(&self.scrollers.structure);
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(ui::list_viewport(
                &self.scrollers.structure_motion,
                &self.scrollers.structure_bar,
                &self.scrollers.structure,
                None,
                None,
                list.into_any_element(),
            ))
            .into_any_element()
    }
    pub(crate) fn render_lyric_structure_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let entry = ttml_editor::entries(&self.lyric_document.render(lyrics::Output::Ttml))
            .ok()
            .and_then(|v| v.get(self.lyric_structure_node).cloned());
        let ruby = entry.as_ref().is_some_and(|e| e.ruby);
        let leaf = entry.as_ref().is_some_and(|e| e.editable_text);
        let group = entry.as_ref().is_some_and(|e| e.kind == "div");
        let content = div()
            .id("ttml-controls")
            .w_full()
            .min_w_0()
            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("ttml-toolbar"))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(label("结构操作"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(px(10.))
                            .bg(ui::tokens::subtle())
                            .children(
                                [
                                    (
                                        "ttml-wrap",
                                        "folder-open",
                                        "创建分组",
                                        ttml_editor::Action::Wrap,
                                    ),
                                    (
                                        "ttml-ungroup",
                                        "minus",
                                        "解除分组",
                                        ttml_editor::Action::Ungroup,
                                    ),
                                    (
                                        "ttml-prev",
                                        "arrow-up",
                                        "同级上移",
                                        ttml_editor::Action::Previous,
                                    ),
                                    (
                                        "ttml-next",
                                        "arrow-down",
                                        "同级下移",
                                        ttml_editor::Action::Next,
                                    ),
                                    (
                                        "ttml-indent",
                                        "skip-forward",
                                        "移入前一个分组",
                                        ttml_editor::Action::Indent,
                                    ),
                                    (
                                        "ttml-outdent",
                                        "skip-back",
                                        "移出当前分组",
                                        ttml_editor::Action::Outdent,
                                    ),
                                    (
                                        "ttml-ruby",
                                        "whole-word",
                                        "为所选句或词添加注音，然后选择新增的注音容器编辑",
                                        ttml_editor::Action::Ruby,
                                    ),
                                    (
                                        "ttml-unruby",
                                        "trash-2",
                                        "移除注音，保留原字",
                                        ttml_editor::Action::RemoveRuby,
                                    ),
                                ]
                                .into_iter()
                                .filter(|(id, _, _, _)| match *id {
                                    "ttml-ungroup" => group,
                                    "ttml-unruby" => ruby,
                                    "ttml-ruby" => !ruby && !group,
                                    _ => true,
                                })
                                .map(
                                    |(id, icon, title, action)| {
                                        ui::icon_button(id, icon, title).on_click(cx.listener(
                                            move |this, _, window, cx| {
                                                this.lyric_structure_action(action, window, cx)
                                            },
                                        ))
                                    },
                                ),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::icon_button("ttml-apply", "check", "应用字段修改")
                            .size(px(ui::metrics::CONTROL_H))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.flush_lyric_structure(window, cx);
                            })),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap(px(12.)).children(
                    (0..9)
                        .filter(|i| {
                            if ruby {
                                *i != 4 && *i != 8
                            } else {
                                *i < 5 || *i == 8 || (leaf && *i == 6)
                            }
                        })
                        .map(|i| {
                            div()
                                .flex_basis(px(200.))
                                .min_w(px(180.))
                                .max_w(px(240.))
                                .flex_grow(1.)
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(label(ttml_editor::LABELS[i]))
                                .child(ui::form_input(&self.lyric_structure_inputs[i]).w_full())
                        }),
                ),
            )
            .child(label(if ruby {
                "注音位置：before 上方 · after 下方 · outside 外侧"
            } else {
                "时间留空表示继承父分组；声部、角色和段落名称按 TTML 属性保存。"
            }));
        div()
            .mx_4()
            .flex_none()
            .relative()
            .min_w_0()
            .overflow_hidden()
            .h(px(if self.workspace_height < 650. {
                130.
            } else {
                224.
            }))
            .children(ui::layout_probe("lyric-controls"))
            .child(
                self.scrollers
                    .structure_form
                    .render("ttml-controls-form", content),
            )
            .into_any_element()
    }
    pub(crate) fn start_lyric_calibration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.audition.pause();
        self.focus_handle.focus(window, cx);
        if self.lyric_calibration.is_running() {
            self.cancel_lyric_calibration();
            self.lyric_calibration.message = "测量已停止，可重新开始。".into();
            cx.notify();
            return;
        }
        self.reset_audition_request();
        let (samples, rate) = self.lyric_calibration.begin_async_start();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.calibration_cancel = cancel.clone();
        self.calibration_generation = self.calibration_generation.wrapping_add(1);
        let generation = self.calibration_generation;
        let load = match self.audition.open_samples(samples, rate, cancel.clone()) {
            Ok(load) => load,
            Err(error) => {
                let _ = self
                    .lyric_calibration
                    .finish_async_start(Err(error.to_string()));
                self.status = format!("无法播放校准鼓点：{error}");
                cx.notify();
                return;
            }
        };
        let task = self.runtime.spawn(async move {
            match tokio::time::timeout(std::time::Duration::from_secs(15), load).await {
                Ok(Ok(Ok(playback))) => Ok(playback),
                Ok(Ok(Err(error))) => Err(format!("{error:#}")),
                Ok(Err(_)) => Err("音频后台线程已关闭校准通道".into()),
                Err(_) => {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    Err(
                        "音频输出设备响应超时，请前往「设置 → 通用 → 音频输出设备」切换输出设备"
                            .into(),
                    )
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = match task.await {
                Ok(outcome) => outcome,
                Err(error) => Err(error.to_string()),
            };
            let started = this
                .update(cx, |this, cx| {
                    if this.calibration_generation != generation {
                        return false;
                    }
                    if !this.lyric_editor_open
                        || this.page != Page::Library
                        || !this.overlay_open(crate::overlays::Overlay::Calibration)
                    {
                        this.cancel_lyric_calibration();
                        return false;
                    }
                    match this.lyric_calibration.finish_async_start(result) {
                        Ok(()) => {
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            this.status = format!("无法播放校准鼓点：{error}");
                            cx.notify();
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !started {
                return;
            }
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        if this.calibration_generation != generation {
                            return false;
                        }
                        if !this.lyric_editor_open
                            || this.page != Page::Library
                            || !this.overlay_open(crate::overlays::Overlay::Calibration)
                        {
                            this.cancel_lyric_calibration();
                            return false;
                        }
                        let Some(sink) = this.lyric_calibration.active_sink() else {
                            return false;
                        };
                        if sink.empty() {
                            this.cancel_lyric_calibration();
                            this.lyric_calibration.result = this.lyric_calibration.measure();
                            this.lyric_calibration.message =
                                if this.lyric_calibration.result.is_some() {
                                    "测量完成。点击「保存补偿」用于之后的打轴。"
                                } else {
                                    "有效跟拍不足或波动较大，请重新测量。"
                                }
                                .into();
                            cx.notify();
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn render_lyric_calibration(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = &self.lyric_calibration;
        let running = c.is_running();
        let playing = c.active_sink().is_some() && !c.loading;
        let position = c
            .active_sink()
            .map(|sink| sink.get_pos().as_millis() as u64)
            .unwrap_or(0);
        let beat = position.saturating_sub(500) * c.bpm as u64 / 60000;
        let content = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .px(px(20.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(label("先听 4 拍准备，再随鼓点按空格、G 或点击敲击 16 次。"))
            .child(calibration_section("鼓点速度"))
            .child(div().flex().child(ui::control_track().children(
                [90, 120, 150].into_iter().map(|bpm| {
                    ui::track_segment(
                        ("calibration-bpm", bpm as u32),
                        format!("{bpm} BPM"),
                        c.bpm == bpm as u32,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.lyric_calibration.is_running() {
                            this.lyric_calibration.bpm = bpm as u32;
                            this.lyric_calibration.offsets.clear();
                            this.lyric_calibration.result = None;
                            cx.notify();
                        }
                    }))
                }),
            )))
            .child(calibration_section("以哪个按键时刻计算延迟"))
            .child(
                div().flex().child(
                    ui::control_track().children(
                        [
                            calibration::Judge::Down,
                            calibration::Judge::Up,
                            calibration::Judge::Midpoint,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, judge)| {
                            ui::track_segment(
                                ("calibration-judge", i),
                                judge.label(),
                                c.judge == judge,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if !this.lyric_calibration.is_running() {
                                        this.lyric_calibration.judge = judge;
                                        this.lyric_calibration.offsets.clear();
                                        this.lyric_calibration.result = None;
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                    ),
                ),
            )
            .child(div().flex().gap_2().children((0..4).map(|i| {
                div()
                    .h(px(12.))
                    .flex_1()
                    .rounded(px(6.))
                    .bg(if playing && i == beat % 4 {
                        ui::tokens::accent()
                    } else {
                        surface()
                    })
            })))
            .child(label(c.message.clone()))
            .child(label(format!(
                "有效跟拍 {}/16 · 已保存补偿 {} ms",
                c.offsets.len(),
                self.settings.lyric_input_latency_ms
            )))
            .when_some(c.result, |d, r| {
                d.child(label(format!(
                    "建议补偿 {} ms · {} 次有效样本 · 中位波动 {:.1} ms",
                    r.delay_ms, r.samples, r.deviation_ms
                )))
            })
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("calibration-actions"))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        if running {
                            ui::icon_button_danger("calibration-start", "square", "停止测量")
                        } else {
                            ui::icon_button_primary("calibration-start", "play", "开始测量", true)
                        }
                        .size(px(ui::metrics::PRIMARY_H))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_lyric_calibration(window, cx)
                        })),
                    )
                    .child(
                        ui::primary_button_state(
                            "calibration-tap",
                            "timer",
                            "随鼓点敲击 · 空格 / G",
                            playing,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.lyric_calibration.press();
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.lyric_calibration.release();
                                cx.notify();
                            }),
                        ),
                    )
                    .when(c.result.is_some(), |d| {
                        d.child(
                            ui::primary_button("calibration-save", "check", "保存补偿").on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(r) = this.lyric_calibration.result {
                                        let mut next = this.settings.clone();
                                        next.lyric_input_latency_ms = r.delay_ms.clamp(-500, 500);
                                        match settings::save_settings(&next) {
                                            Ok(()) => {
                                                let clamped = next.lyric_input_latency_ms;
                                                this.settings = next;
                                                this.lyric_latency = clamped;
                                                this.cancel_lyric_calibration();
                                                this.close_overlay(
                                                    crate::overlays::Overlay::Calibration,
                                                    cx,
                                                );
                                                this.status =
                                                    format!("已保存输入补偿 {} ms", clamped);
                                            }
                                            Err(e) => this.status = format!("保存补偿失败：{e}"),
                                        }
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                    }),
            )
            .child(label(format!(
                "单轮最长 {:.1} 秒 · 更换输出设备或蓝牙模式后请重新校准",
                c.duration_ms() as f64 / 1000.
            )));
        div()
            .id("calibration-view")
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("calibration-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .child(content),
            )
    }
    pub(crate) fn close_lyric_calibration(&mut self, cx: &mut Context<Self>) {
        self.cancel_lyric_calibration();
        self.close_overlay(crate::overlays::Overlay::Calibration, cx);
        cx.notify();
    }
    pub(crate) fn render_calibration_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::modal_scrim("calibration-overlay").child(ui::dialog_entrance(
            "calibration-entrance",
            ui::dialog_panel()
                .relative()
                .children(ui::layout_probe("calibration-dialog"))
                .w_full()
                .max_w(px(600.))
                .h_full()
                .max_h(px(480.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_top_layer(cx)))
                .child(ui::dialog_header(
                    "校准打轴按键延迟",
                    Some("基于音频采样时钟测算输入延迟".into()),
                    Some(
                        ui::icon_button("close-calibration", "x", "关闭校准 · Esc")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.close_lyric_calibration(cx)),
                            )
                            .into_any_element(),
                    ),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.render_lyric_calibration(cx)),
                ),
        ))
    }
}
