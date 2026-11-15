//! TTML visual structure/ruby and sample-clock calibration views.
use crate::workspace::{label, line, surface};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;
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
        match ttml_editor::apply(&source, self.lyric_structure_node, &fields) {
            Ok(text) => {
                self.lyric_document = lyrics::Document::parse(&text);
                self.replace_lyric_source(text, window, cx);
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
        match ttml_editor::action(&source, self.lyric_structure_node, action) {
            Ok(text) => {
                self.lyric_document = lyrics::Document::parse(&text);
                self.replace_lyric_source(text, window, cx);
                self.lyric_structure_select(self.lyric_structure_node, window, cx);
                self.status = "结构草稿已更新，可撤销后重做".into();
            }
            Err(e) => self.status = e.to_string(),
        }
        cx.notify();
    }
    pub(crate) fn render_lyric_structure(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = ttml_editor::entries(&self.lyric_document.render(lyrics::Output::Ttml))
            .unwrap_or_default();
        let entity = cx.entity();
        let list = uniform_list("ttml-tree", entries.len(), move |range, _, cx| {
            entity.update(cx, |this, cx| {
                range
                    .filter_map(|i| entries.get(i))
                    .map(|e| {
                        let index = e.id;
                        div()
                            .id(("ttml-node", index))
                            .relative()
                            .w_full()
                            .min_w_0()
                            .h(px(48.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(line())
                            .when(index == this.lyric_structure_node, |d| d.bg(surface()))
                            .child(div().w(px((e.depth.min(7) * 12) as f32)).flex_none())
                            .child(ui::icon(
                                if e.kind == "div" {
                                    "folder-open"
                                } else if e.ruby {
                                    "whole-word"
                                } else {
                                    "audio-lines"
                                },
                                16.,
                                theme_color(0x68707b, 0xaeb8c6),
                            ))
                            .child(
                                label(if e.ruby {
                                    "注音".to_owned()
                                } else {
                                    e.kind.clone()
                                })
                                .w(px(36.))
                                .flex_none(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(48.))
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
                                        .child(
                                            label(
                                                [
                                                    e.fields[4].as_str(),
                                                    e.fields[2].as_str(),
                                                    e.fields[3].as_str(),
                                                ]
                                                .into_iter()
                                                .filter(|s| !s.is_empty())
                                                .collect::<Vec<_>>()
                                                .join(" · "),
                                            )
                                            .w_full()
                                            .truncate(),
                                        )
                                    }),
                            )
                            .child(label(e.fields[0].clone()).w(px(85.)).truncate())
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
        .track_scroll(self.scrollers.structure.clone());
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(list)
            .child(
                self.scrollers
                    .structure_motion
                    .region(crate::smooth_scroll::Target::Uniform(
                        self.scrollers.structure.clone(),
                    )),
            )
            .child(crate::smooth_scroll::vertical_bar(
                &self.scrollers.structure_bar,
                &self.scrollers.structure,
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
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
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
                        .map(|(id, icon, title, action)| {
                            ui::icon_button(id, icon, title).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.lyric_structure_action(action, window, cx)
                                },
                            ))
                        }),
                    )
                    .child(
                        ui::icon_button("ttml-apply", "check", "应用字段修改").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.flush_lyric_structure(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_2().children(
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
                                .min_w(px(175.))
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(label(ttml_editor::LABELS[i]))
                                .child(TextInput::new(&self.lyric_structure_inputs[i]))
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
        self.playback = None;
        self.focus_handle.focus(window);
        if self.lyric_calibration.audio.is_some() {
            self.lyric_calibration.stop();
            self.lyric_calibration.message = "测量已停止，可重新开始。".into();
            cx.notify();
            return;
        }
        if let Err(e) = self.lyric_calibration.start() {
            self.status = format!("无法播放校准鼓点：{e}");
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        if !this.lyric_editor_open
                            || this.page != Page::Library
                            || !this.lyric_calibration_open
                        {
                            this.lyric_calibration.stop();
                            return false;
                        }
                        let Some(a) = this.lyric_calibration.audio.as_ref() else {
                            return false;
                        };
                        if a.sink.empty() {
                            this.lyric_calibration.stop();
                            this.lyric_calibration.result = this.lyric_calibration.measure();
                            this.lyric_calibration.message =
                                if this.lyric_calibration.result.is_some() {
                                    "测量完成。点击「保存延迟补偿」用于之后的打轴。"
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
        let position = c
            .audio
            .as_ref()
            .map(|a| a.sink.get_pos().as_millis() as u64)
            .unwrap_or(0);
        let beat = position.saturating_sub(500) * c.bpm as u64 / 60000;
        div()
            .id("calibration-view")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(label(
                "听到鼓点后，按空格、G 或点击跟拍。先听 4 拍，再连续跟拍 16 次。",
            ))
            .child(label(
                "测量按键相对音频采样时钟的延迟；不会自动改动歌词时间。",
            ))
            .child(label("鼓点速度"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children([90, 120, 150].into_iter().map(|bpm| {
                        ui::segment(
                            ("calibration-bpm", bpm as u32),
                            format!("{bpm} BPM"),
                            c.bpm == bpm as u32,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.lyric_calibration.audio.is_none() {
                                this.lyric_calibration.bpm = bpm as u32;
                                this.lyric_calibration.offsets.clear();
                                this.lyric_calibration.result = None;
                                cx.notify();
                            }
                        }))
                    })),
            )
            .child(label("以哪个按键时刻计算延迟"))
            .child(
                div().flex().flex_wrap().gap_2().children(
                    [
                        calibration::Judge::Down,
                        calibration::Judge::Up,
                        calibration::Judge::Midpoint,
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, judge)| {
                        ui::segment(("calibration-judge", i), judge.label(), c.judge == judge)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.lyric_calibration.audio.is_none() {
                                    this.lyric_calibration.judge = judge;
                                    this.lyric_calibration.offsets.clear();
                                    this.lyric_calibration.result = None;
                                    cx.notify();
                                }
                            }))
                    }),
                ),
            )
            .child(div().flex().gap_2().children((0..4).map(|i| {
                div().h(px(12.)).flex_1().rounded(px(6.)).bg(
                    if c.audio.is_some() && i == beat % 4 {
                        theme_color(0x4b85b2, 0xa0c8eb)
                    } else {
                        surface()
                    },
                )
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
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        ui::icon_text_button(
                            "calibration-start",
                            if c.audio.is_some() { "pause" } else { "play" },
                            if c.audio.is_some() {
                                "停止测量"
                            } else {
                                "播放鼓点并测量"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_lyric_calibration(window, cx)
                        })),
                    )
                    .child(
                        ui::icon_text_button("calibration-tap", "timer", "随鼓点点击 · 空格 / G")
                            .when(c.audio.is_none(), |d| d.opacity(0.35).cursor_default())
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
                            ui::icon_text_button("calibration-save", "check", "保存延迟补偿")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(r) = this.lyric_calibration.result {
                                        let mut next = this.settings.clone();
                                        next.lyric_input_latency_ms = r.delay_ms.clamp(-500, 500);
                                        match settings::save_settings(&next) {
                                            Ok(()) => {
                                                this.settings = next;
                                                this.lyric_latency = r.delay_ms;
                                                this.lyric_calibration.stop();
                                                this.lyric_calibration_open = false;
                                                this.status =
                                                    format!("已保存输入补偿 {} ms", r.delay_ms);
                                            }
                                            Err(e) => this.status = format!("保存补偿失败：{e}"),
                                        }
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .child(label(format!(
                "本轮最长 {:.1} 秒；前四拍准备，后十六拍记录。更换输出设备或蓝牙模式后请重新测量。",
                c.duration_ms() as f64 / 1000.
            )))
    }
    pub(crate) fn close_lyric_calibration(&mut self, cx: &mut Context<Self>) {
        self.lyric_calibration.stop();
        self.lyric_calibration_open = false;
        cx.notify();
    }
    pub(crate) fn render_calibration_dialog(&self, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
            .p_4()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("calibration-dialog"))
                    .size_full()
                    .max_w(px(600.))
                    .max_h(px(520.))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded(px(14.))
                    .bg(theme_color(0xffffff, 0x222326))
                    .border_1()
                    .border_color(crate::workspace::line())
                    .shadow_lg()
                    .overflow_hidden()
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("校准打轴按键延迟"),
                            )
                            .child(
                                ui::icon_button("close-calibration", "x", "关闭校准 · Esc")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_lyric_calibration(cx)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_lyric_calibration(cx)),
                    ),
            )
    }
}
