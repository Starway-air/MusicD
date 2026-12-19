//! One editor with configured matching plus dedicated lyric/cover candidate dialogs.
use crate::workspace::{MatchScope, empty, label};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;
use gpui_component::scroll::ScrollableElement;
use library::MetadataField;
fn border() -> Rgba {
    theme_rgba(0x0000000e, 0xffffff12)
}
fn card() -> Rgba {
    theme_color(0xf7f8fa, 0x242528)
}
impl MusicDesk {
    pub(crate) fn render_tag_workspace(&self, cx: &mut Context<Self>) -> Div {
        let filename = self
            .selected_library_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let save_reason = self.tag_save_reason(cx);
        let can_save = save_reason.is_none();
        div()
            .relative()
            .children(ui::layout_probe("tag-workspace"))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header_parts(
                vec![
                    ui::icon_button("back-library", "arrow-left", "返回曲库")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.matching_busy {
                                this.editor_open = false;
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                ],
                "手动匹配与编辑",
                Some(format!("{filename} · 确认后保存写入文件")),
                vec![
                    ui::icon_button("parse-filename-tags", "pencil", "从文件名反推标题/歌手/音轨号")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let Some(path) = this.selected_library_path.clone() else {
                                return;
                            };
                            let parsed = crate::library_health::parse_tags_from_filename(&path);
                            let mut applied = 0usize;
                            if let Some(title) = parsed.title {
                                this.title_input
                                    .update(cx, |input, cx| input.set_value(title, window, cx));
                                this.library_fields[0] = true;
                                applied += 1;
                            }
                            if let Some(artist) = parsed.artist {
                                this.artist_input
                                    .update(cx, |input, cx| input.set_value(artist, window, cx));
                                this.library_fields[1] = true;
                                applied += 1;
                            }
                            if let Some(num) = parsed.track_number {
                                this.extra_tag_inputs[3].update(cx, |input, cx| {
                                    input.set_value(num.to_string(), window, cx)
                                });
                                this.library_fields[7] = true;
                                applied += 1;
                            }
                            if applied > 0 {
                                this.show_toast(
                                    &format!("已从文件名反推 {applied} 项标签，确认后点击保存"),
                                    false,
                                    cx,
                                );
                            } else {
                                this.show_toast("未能从文件名解析出有效标签", true, cx);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    ui::icon_button("lossless-spectrum-check", "audio-lines", "频谱真假无损检测")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(path) = this.selected_library_path.clone() else {
                                return;
                            };
                            this.show_toast("正在分析音频高频频谱…", false, cx);
                            let check_path = path.clone();
                            let task = this.runtime.spawn_blocking(move || {
                                crate::audio_analysis::detect_lossless_authenticity(&check_path)
                            });
                            cx.spawn(async move |this, cx| {
                                let result = task.await;
                                let _ = this.update(cx, |this, cx| match result {
                                    Ok(Ok(report)) => {
                                        let is_suspect = report.verdict
                                            == crate::audio_analysis::LosslessVerdict::SuspectTranscode;
                                        this.show_toast(&report.summary, is_suspect, cx);
                                        this.lossless_check_result = Some((path, report));
                                        cx.notify();
                                    }
                                    Ok(Err(err)) => {
                                        this.show_toast(&format!("频谱检测失败：{err}"), true, cx);
                                    }
                                    Err(err) => {
                                        this.show_toast(&format!("频谱检测任务异常：{err}"), true, cx);
                                    }
                                });
                            })
                            .detach();
                        }))
                        .into_any_element(),
                    ui::icon_button("configured-match", "scan-search", "按设置匹配标签")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_match_picker(MatchScope::Configured, cx)
                        }))
                        .into_any_element(),
                ],
            ))
            .child(self.tag_draft(cx))
            .child(
                div()
                    .relative()
                    .children(ui::layout_probe("tag-footer"))
                    .flex_none()
                    .min_h(px(56.))
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(border())
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(label(self.status.clone()).flex_1().min_w_0().truncate())
                    .child(
                        ui::primary_button_state(
                            "save-tags",
                            "save",
                            if self.matching_busy {
                                "正在处理…"
                            } else {
                                "保存修改"
                            },
                            can_save,
                        )
                        .children(ui::layout_probe("save-tag-button"))
                        .relative()
                        .tooltip(move |_, cx| {
                            cx.new(|_| {
                                gpui_component::tooltip::Tooltip::new(
                                    save_reason.unwrap_or("保存到歌曲文件"),
                                )
                            })
                            .into()
                        })
                        .when(can_save, |d| {
                            d.on_click(cx.listener(|this, _, window, cx| {
                                this.apply_library_fields(window, cx)
                            }))
                        }),
                    ),
            )
    }
    pub(crate) fn open_match_picker(&mut self, scope: MatchScope, cx: &mut Context<Self>) {
        if self.matching_busy {
            return;
        }
        self.scrollers
            .candidates
            .scroll_to_item(0, ScrollStrategy::Top);
        self.match_scope = scope;
        self.open_overlay(crate::overlays::Overlay::MatchPicker, cx);
        self.find_candidates(cx);
        cx.notify();
    }
    /// Capability string for the current picker mode.
    fn match_capability_name(&self) -> &'static str {
        match self.match_scope {
            MatchScope::Single(8) => "searchCovers",
            MatchScope::Single(3) => "getLyrics",
            _ => "searchSongs",
        }
    }
    /// Inline checklist limiting which sources the candidate list shows.
    fn match_source_filter_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let options =
            crate::source_filter::tag_options(self.match_capability_name(), &self.settings);
        let filter = self.match_source_filter.clone();
        let visible = options
            .iter()
            .filter(|(key, _)| filter.visible(key))
            .count();
        let label = if filter.any_hidden() || options.len() < 11 {
            format!("来源 {visible}/{}", options.len())
        } else {
            "筛选来源".to_string()
        };
        let open = self.match_source_menu_open;
        div()
            .relative()
            .flex_none()
            .child(
                ui::source_filter_trigger("match-source-filter", label, open).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.match_source_menu_open = !open;
                        cx.notify();
                    }),
                ),
            )
            .when(open, |d| {
                let panel = ui::components::elevated_surface(div())
                    .id("match-source-filter-floating")
                    .w(px(340.))
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.match_source_menu_open = false;
                        cx.notify();
                    }))
                    .child(self.match_source_filter_panel(cx));
                d.child(ui::filter_popover(
                    Anchor::TopRight,
                    ui::fade_panel("match-source-filter-panel", self.anim.popover_seq, panel),
                ))
            })
    }

    fn match_source_filter_panel(&self, cx: &mut Context<Self>) -> Div {
        let options =
            crate::source_filter::tag_options(self.match_capability_name(), &self.settings);
        let filter = self.match_source_filter.clone();
        let visible = options
            .iter()
            .filter(|(key, _)| filter.visible(key))
            .count();
        let all_checked =
            !options.is_empty() && filter.all_visible(options.iter().map(|(key, _)| key.as_str()));
        let mut builtins: Vec<(String, String)> = Vec::new();
        let mut plugins_list: Vec<(String, String)> = Vec::new();
        for (key, name) in &options {
            if key.starts_with("builtin:") {
                builtins.push((key.clone(), name.clone()));
            } else {
                plugins_list.push((key.clone(), name.clone()));
            }
        }
        let make_chip = |prefix: &'static str, index: usize, key: String, name: String| {
            ui::filter_chip((prefix, index), name, filter.visible(&key))
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.dispatch_action(
                        Box::new(crate::source_filter::ToggleSourceFilter {
                            scope: 1,
                            key: key.clone(),
                        }),
                        cx,
                    );
                }))
                .into_any_element()
        };
        let mut sections = Vec::new();
        if !builtins.is_empty() {
            let total = builtins.len();
            let vis = builtins.iter().filter(|(k, _)| filter.visible(k)).count();
            sections.push(ui::SourceFilterSection {
                title: "内置来源".into(),
                subtitle: Some(format!("{vis}/{total}")),
                header_action: None,
                rows: builtins
                    .into_iter()
                    .enumerate()
                    .map(|(i, (k, n))| make_chip("match-filter-builtin", i, k, n))
                    .collect(),
            });
        }
        if !plugins_list.is_empty() {
            let total = plugins_list.len();
            let vis = plugins_list
                .iter()
                .filter(|(k, _)| filter.visible(k))
                .count();
            sections.push(ui::SourceFilterSection {
                title: "已安装插件".into(),
                subtitle: Some(format!("{vis}/{total}")),
                header_action: None,
                rows: plugins_list
                    .into_iter()
                    .enumerate()
                    .map(|(i, (k, n))| make_chip("match-filter-plugin", i, k, n))
                    .collect(),
            });
        }
        let toggle_all = ui::icon_button_active(
            "match-filter-all",
            "list-checks",
            if all_checked {
                "全部取消勾选"
            } else {
                "全部勾选"
            },
            all_checked,
        )
        .size(px(24.))
        .on_click(cx.listener(|_, _, window, cx| {
            window.dispatch_action(
                Box::new(crate::source_filter::ToggleSourceFilter {
                    scope: 1,
                    key: String::new(),
                }),
                cx,
            );
        }))
        .into_any_element();
        ui::grouped_source_filter_panel(
            "match-filter-scroll",
            format!("{visible}/{}", options.len()),
            all_checked,
            toggle_all,
            sections,
        )
    }
    pub(crate) fn render_match_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::modal_scrim("match-dialog-overlay").child(ui::dialog_entrance(
            "match-dialog-entrance",
            ui::dialog_panel()
                .relative()
                .children(ui::layout_probe("match-dialog"))
                .w_full()
                .max_w(px(720.))
                .h(px(if self.compact_layout { 420. } else { 560. }))
                .max_h(px(640.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if !this.match_source_menu_open {
                        this.dismiss_top_layer(cx);
                    }
                }))
                .child(ui::dialog_header(
                    match self.match_scope {
                        MatchScope::Single(3) => "匹配并覆盖歌词",
                        MatchScope::Single(8) => "匹配并覆盖封面",
                        _ => "按设置匹配标签",
                    },
                    Some("按匹配度排序 · 仅写入勾选字段".into()),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .children(ui::layout_probe("match-source-filter"))
                            .child(self.match_source_filter_button(cx))
                            .child(
                                ui::icon_button("close-match-dialog", "x", "关闭候选窗口")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.candidate_scope.cancel();
                                        this.candidate_searching = false;
                                        this.match_source_menu_open = false;
                                        this.match_candidates_all.clear();
                                        this.close_overlay(
                                            crate::overlays::Overlay::MatchPicker,
                                            cx,
                                        );
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                    ),
                ))
                .child(self.candidate_list(cx).flex_1())
                .child(ui::dialog_footer(
                    Some(if self.matching_busy {
                        "正在搜索或载入候选…".to_string()
                    } else {
                        self.status.clone()
                    }),
                    Vec::new(),
                )),
        ))
    }
    fn candidate_list(&self, cx: &mut Context<Self>) -> Div {
        let count = self.match_candidates.len();
        let view = cx.entity().downgrade();
        let covers = self.match_scope == MatchScope::Single(8);
        let available = (self.workspace_width - 64.).clamp(200., 668.);
        let columns = if available >= 580. {
            3
        } else if available >= 340. {
            2
        } else {
            1
        };
        let width =
            ((available - 32. - (columns - 1) as f32 * 12.) / columns as f32).clamp(120., 220.);
        let list = if covers {
            uniform_list(
                "cover-candidates",
                count.div_ceil(columns),
                move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        range
                            .map(|row| {
                                div()
                                    .px_4()
                                    .pb_3()
                                    .h(px(width + 100.))
                                    .flex()
                                    .gap_3()
                                    .children(
                                        (row * columns..((row + 1) * columns).min(count)).map(
                                            |index| {
                                                let c = this.match_candidates[index].clone();
                                                let thumb = this.thumbnail_at_with_size(
                                                    c.song.key(),
                                                    None,
                                                    c.song.cover_url.clone(),
                                                    width - 16.,
                                                    true,
                                                    cx,
                                                );
                                                div()
                                                    .id(("cover-candidate", index))
                                                    .relative()
                                                    .when(index == 0, |d| {
                                                        d.children(ui::layout_probe(
                                                            "cover-candidate",
                                                        ))
                                                    })
                                                    .w(px(width))
                                                    .h(px(width + 88.))
                                                    .flex_none()
                                                    .min_w_0()
                                                    .p_2()
                                                    .rounded(px(10.))
                                                    .border_1()
                                                    .border_color(border())
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(card()))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(thumb)
                                                    .child(ui::overflow_text(
                                                        ("cover-cand-title", index),
                                                        c.song.title.clone(),
                                                        13.,
                                                        FontWeight::MEDIUM,
                                                        ui::tokens::text(),
                                                        None,
                                                        true,
                                                    ))
                                                    .child(ui::overflow_text(
                                                        ("cover-cand-album", index),
                                                        c.song.album.clone(),
                                                        12.,
                                                        FontWeight::NORMAL,
                                                        ui::tokens::text_secondary(),
                                                        None,
                                                        true,
                                                    ))
                                                    .child(ui::overflow_text(
                                                        ("cover-cand-artist", index),
                                                        format!(
                                                            "{} · {}",
                                                            c.song.artist,
                                                            c.song.source_label()
                                                        ),
                                                        12.,
                                                        FontWeight::NORMAL,
                                                        ui::tokens::text_tertiary(),
                                                        None,
                                                        true,
                                                    ))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.choose_candidate(index, window, cx)
                                                        },
                                                    ))
                                            },
                                        ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    })
                    .unwrap_or_default()
                },
            )
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
            .size_full()
            .track_scroll(&self.scrollers.candidates)
            .into_any_element()
        } else {
            uniform_list("tag-candidates", count, move |range, _, cx| {
                view.update(cx, |this, cx| {
                    range
                        .map(|index| {
                            let c = this.match_candidates[index].clone();
                            let thumb =
                                this.thumbnail(c.song.key(), None, c.song.cover_url.clone(), cx);
                            div()
                                .id(("tag-candidate", index))
                                .w_full()
                                .h(px(76.))
                                .px(px(20.))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .border_b_1()
                                .border_color(border())
                                .cursor_pointer()
                                .hover(|s| s.bg(ui::tokens::subtle()))
                                .child(thumb)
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
                                                .child(div().flex_1().min_w_0().child(
                                                    ui::overflow_text(
                                                        ("tag-cand-title", index),
                                                        c.song.title.clone(),
                                                        13.,
                                                        FontWeight::MEDIUM,
                                                        ui::tokens::text(),
                                                        None,
                                                        true,
                                                    ),
                                                ))
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .h(px(18.))
                                                        .px(px(6.))
                                                        .rounded(px(6.))
                                                        .bg(ui::tokens::accent_soft())
                                                        .text_size(px(11.))
                                                        .line_height(px(18.))
                                                        .text_color(ui::tokens::accent())
                                                        .child(format!("{:.0}%", c.score * 100.)),
                                                ),
                                        )
                                        .child(ui::overflow_text(
                                            ("tag-cand-artist", index),
                                            format!("{} · {}", c.song.artist, c.song.album),
                                            12.,
                                            FontWeight::NORMAL,
                                            ui::tokens::text_secondary(),
                                            None,
                                            true,
                                        ))
                                        .child(ui::overflow_text(
                                            ("tag-cand-source", index),
                                            format!(
                                                "{} · {}",
                                                c.song.source_label(),
                                                c.song.duration_text()
                                            ),
                                            11.5,
                                            FontWeight::NORMAL,
                                            ui::tokens::text_tertiary(),
                                            None,
                                            true,
                                        )),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_candidate(index, window, cx)
                                }))
                                .into_any_element()
                        })
                        .collect()
                })
                .unwrap_or_default()
            })
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
            .size_full()
            .track_scroll(&self.scrollers.candidates)
            .into_any_element()
        };
        div()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(20.))
                    .py(px(12.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(
                            TextInput::new(&self.match_query)
                                .h(px(34.))
                                .prefix(ui::icon("search", 15., ui::tokens::text_secondary())),
                        ),
                    )
                    .child(
                        ui::icon_button_primary(
                            "search-match-candidates",
                            "search",
                            "搜索匹配候选",
                            true,
                        )
                        .size(px(34.))
                        .on_click(cx.listener(|this, _, _, cx| this.find_candidates(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .children(ui::layout_probe("candidate-list"))
                    .overflow_hidden()
                    .when(count > 0, |d| {
                        d.child(list)
                            .child(gpui_component::scroll::Scrollbar::vertical(
                                &self.scrollers.candidates,
                            ))
                    })
                    .when(count == 0, |d| {
                        d.child(empty(
                            "search",
                            if self.matching_busy || self.candidate_searching {
                                "正在搜索…"
                            } else {
                                "暂无候选"
                            },
                            "修改关键词后重新搜索",
                        ))
                    }),
            )
    }
    fn tag_input(&self, index: usize, input: &Entity<crate::WrappedInputState>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(label(MetadataField::LABELS[index]))
            .child(TextInput::new(input).w_full().min_h(px(34.)))
    }
    fn tag_draft(&self, cx: &mut Context<Self>) -> Div {
        let cover = div()
            .relative()
            .children(ui::layout_probe("editor-cover"))
            .flex_1()
            .min_w_0()
            .h(px(390.))
            .rounded(px(ui::metrics::RADIUS_CARD))
            .overflow_hidden()
            .bg(card())
            .border_1()
            .border_color(border())
            .flex()
            .flex_col()
            .child(
                div()
                    .id("cover-enlarge")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(self.draft_cover_image.is_some(), |d| {
                        d.cursor_pointer().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                                if e.click_count == 2 {
                                    this.focus_handle.focus(window, cx);
                                    this.open_overlay(crate::overlays::Overlay::CoverViewer, cx);
                                    this.cover_zoom = 1.;
                                    this.cover_scroll.set_offset(point(px(0.), px(0.)));
                                    cx.notify();
                                }
                            }),
                        )
                    })
                    .when_some(self.draft_cover_image.clone(), |d, image| {
                        d.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when_some(self.draft_cover_dimensions, |d, (w, h)| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_2()
                                .right_2()
                                .px_2()
                                .py_1()
                                .rounded(px(5.))
                                .bg(rgba(0x00000099))
                                .text_color(rgb(0xffffff))
                                .text_size(px(12.))
                                .child(format!("{w} × {h}")),
                        )
                    })
                    .when(self.draft_cover.is_none(), |d| {
                        d.child(ui::icon("image", 46., theme_color(0xa7aab0, 0x73767d)))
                    }),
            )
            .child(
                div()
                    .h(px(40.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .border_t_1()
                    .border_color(border())
                    .child(
                        ui::icon_button("match-cover", "search", "搜索封面").on_click(cx.listener(
                            |this, _, _, cx| this.open_match_picker(MatchScope::Single(8), cx),
                        )),
                    )
                    .child(
                        ui::icon_button("import-cover-image", "image-plus", "选择本地图片")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.import_cover(window, cx)),
                            ),
                    )
                    .child(
                        ui::icon_button("export-cover-image", "download", "保存封面到本地")
                            .when(self.draft_cover.is_none(), |d| {
                                d.opacity(0.35).cursor_default()
                            })
                            .when(self.draft_cover.is_some(), |d| {
                                d.on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.export_cover(window, cx)
                                    }),
                                )
                            }),
                    ),
            );
        div()
            .relative()
            .children(ui::layout_probe("tag-draft"))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("tag-draft-scroll")
                    .w(px(self.workspace_width))
                    .min_w_0()
                    .pl(px(20.))
                    .pr(px(28.))
                    .py(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(px(20.))
                            .items_start()
                            .child(cover)
                            .child(
                                div()
                                    .relative()
                                    .children(ui::layout_probe("editor-identity"))
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(390.))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .child(self.tag_input(0, &self.title_input))
                                    .child(self.tag_input(1, &self.artist_input))
                                    .child(self.tag_input(2, &self.album_input))
                                    .child(self.tag_input(6, &self.extra_tag_inputs[2]))
                                    .child(self.tag_input(4, &self.extra_tag_inputs[0]))
                                    .child(self.tag_input(7, &self.extra_tag_inputs[3])),
                            ),
                    )
                    .child(
                        div().flex().flex_wrap().gap_4().children(
                            library::MetadataField::EXTRA_INPUTS
                                .into_iter()
                                .enumerate()
                                .filter(|(i, _)| ![0, 2, 3].contains(i))
                                .map(|(i, f)| {
                                    (
                                        library::MetadataField::ALL
                                            .iter()
                                            .position(|x| *x == f)
                                            .unwrap(),
                                        &self.extra_tag_inputs[i],
                                    )
                                })
                                .map(|(index, input)| {
                                    div()
                                        .flex_1()
                                        .flex_basis(px(150.))
                                        .min_w(px(130.))
                                        .child(self.tag_input(index, input))
                                }),
                        ),
                    )
                    .child(
                        div()
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .p(px(16.))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(self.field_heading(3, cx))
                            .child(label(format!(
                                "{} 行歌词",
                                lyrics::Document::parse(&self.lyrics_input.read(cx).value())
                                    .lines
                                    .len()
                            )))
                            .child(
                                div()
                                    .max_h(px(64.))
                                    .overflow_hidden()
                                    .text_size(px(12.))
                                    .line_height(px(20.))
                                    .text_color(theme_color(0x85878c, 0x929599))
                                    .child(
                                        lyrics::Document::parse(
                                            &self.lyrics_input.read(cx).value(),
                                        )
                                        .lines
                                        .iter()
                                        .take(3)
                                        .map(|l| l.text.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n"),
                                    ),
                            )
                            .child(
                                ui::icon_button(
                                    "edit-lyric-document",
                                    "audio-lines",
                                    "打开歌词工作台",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        *this.scrollers.lyric_layout.borrow_mut() = None;
                                        this.scrollers.lyric_motion.stop();
                                        this.lyric_last_followed_line = None;
                                        this.lyric_document = lyrics::Document::parse(
                                            &this.lyrics_input.read(cx).value(),
                                        );
                                        this.lyric_mode = lyrics::Mode::Preview;
                                        this.lyric_editor_open = true;
                                        if let Some(pos) = this
                                            .lyric_playback()
                                            .map(|p| p.sink.get_pos().as_millis() as u64)
                                        {
                                            this.audition.set_speed(this.lyric_speed);
                                            this.sync_audition_lyric_document();
                                            if this.settings.lyric_follow_playback {
                                                let line = lyrics::playing_line(
                                                    &this.lyric_document.lines,
                                                    pos,
                                                );
                                                this.scrollers
                                                    .lyric_motion
                                                    .request_snap(line.unwrap_or(0));
                                                this.lyric_last_followed_line = line;
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .map(|d| self.scrollers.tag_form.render("tag-form-scroll", d)),
            )
    }
    fn field_heading(&self, index: usize, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(MetadataField::LABELS[index]))
            .child(
                ui::icon_button(
                    ("match-single-field", index),
                    "search",
                    if index == 3 {
                        "搜索并覆盖歌词"
                    } else {
                        "搜索并覆盖封面"
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_match_picker(MatchScope::Single(index), cx)
                })),
            )
    }
    pub(crate) fn draft_metadata(&self, cx: &App) -> library::TrackMetadata {
        library::TrackMetadata {
            title: self.title_input.read(cx).value().to_string(),
            artist: self.artist_input.read(cx).value().to_string(),
            album: self.album_input.read(cx).value().to_string(),
            lyrics: self.lyrics_input.read(cx).value().to_string(),
            album_artist: self.extra_tag_inputs[0].read(cx).value().to_string(),
            genre: self.extra_tag_inputs[1].read(cx).value().to_string(),
            year: self.extra_tag_inputs[2].read(cx).value().to_string(),
            track_number: self.extra_tag_inputs[3].read(cx).value().to_string(),
            extra: library::MetadataField::EXTRA_INPUTS
                .into_iter()
                .zip(self.extra_tag_inputs.iter())
                .filter_map(|(f, input)| {
                    f.extra_key()
                        .map(|key| (key.to_owned(), input.read(cx).value().to_string()))
                })
                .collect(),
            has_cover: self.draft_cover.is_some(),
            cover: self.draft_cover.clone(),
        }
    }
    pub(crate) fn draft_field_mask(&self, cx: &App) -> [bool; 22] {
        let new = self.draft_metadata(cx);
        let old = self
            .selected_library_path
            .as_ref()
            .and_then(|path| self.library_track(path));
        std::array::from_fn(|i| {
            if i == 8 {
                self.library_fields[8] && new.cover != self.draft_original_cover
            } else {
                old.is_some_and(|t| {
                    MetadataField::ALL[i].value(&new) != MetadataField::ALL[i].value(&t.metadata)
                })
            }
        })
    }

    pub(crate) fn tag_save_reason(&self, cx: &App) -> Option<&'static str> {
        if self.matching_busy {
            return Some("正在处理，请稍候");
        }
        let Some(old) = self
            .selected_library_path
            .as_ref()
            .and_then(|path| self.library_track(path))
        else {
            return Some("未选择歌曲");
        };
        if !old.writable {
            return Some("歌曲文件只读，无法保存");
        }
        let incoming = self.draft_metadata(cx);
        let mask = self.draft_field_mask(cx);
        let year = incoming.year.trim();
        if mask[6]
            && !year.is_empty()
            && (year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()))
        {
            return Some("年份应为四位数字，留空可清除");
        }
        let track_number = incoming.track_number.trim();
        if mask[7] && !track_number.is_empty() && track_number.parse::<u32>().is_err() {
            return Some("音轨序号应为非负整数，留空可清除");
        }
        let changed = MetadataField::ALL.into_iter().enumerate().any(|(i, f)| {
            if !mask[i] {
                return false;
            }
            let configured = self.field_sources[i].is_some()
                && !self.draft_force_fields[i]
                && self.draft_matched_values[i].as_deref() == Some(f.value(&incoming));
            if configured
                && (f.value(&incoming).trim().is_empty()
                    || (!self.settings.overwrite_existing_tags
                        && !f.value(&old.metadata).trim().is_empty()))
            {
                return false;
            }
            if i == 8 {
                incoming.cover != self.draft_original_cover
            } else {
                f.value(&incoming) != f.value(&old.metadata)
            }
        });
        if !changed {
            return Some("没有可保存的修改");
        }
        if mask[3] && (!self.settings.embed_lyrics && !self.settings.save_sidecar_lrc) {
            return Some("请先在设置中启用歌词内嵌或 LRC 保存");
        }
        if mask[3]
            && !incoming.lyrics.is_empty()
            && lyrics::validate_source(&incoming.lyrics).is_err()
        {
            return Some("歌词时间或格式无效，请先修正");
        }
        None
    }
    pub(crate) fn set_draft_cover(&mut self, cover: Option<Arc<Vec<u8>>>) {
        self.draft_cover_dimensions = cover
            .as_ref()
            .and_then(|b| crate::thumbnails::dimensions(b));
        self.draft_cover_image = cover.as_ref().map(|bytes| {
            let format = if bytes.starts_with(b"\x89PNG") {
                ImageFormat::Png
            } else {
                ImageFormat::Jpeg
            };
            Arc::new(Image::from_bytes(format, bytes.as_ref().clone()))
        });
        self.draft_cover = cover;
    }
    fn export_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_dialog_open {
            return;
        }
        let Some(bytes) = self.draft_cover.clone() else {
            return;
        };
        let ext = if bytes.starts_with(b"\x89PNG") {
            "png"
        } else {
            "jpg"
        };
        let stem = self
            .selected_library_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .unwrap_or_default()
            .to_string_lossy();
        let dialog = folder_dialog::build(window)
            .set_file_name(format!("{stem}-cover.{ext}"))
            .add_filter("封面图片", &[ext]);
        self.folder_dialog_open = true;
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let file = dialog.save_file().await;
            let task = if let Some(file) = file {
                let mut path = file.path().to_owned();
                Some(runtime.spawn_blocking(move || -> std::io::Result<()> {
                    if path.extension().is_none() {
                        // The dialog did not confirm an existing file with an appended extension.
                        path.set_extension(ext);
                        use std::io::Write;
                        return std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(path)?
                            .write_all(bytes.as_slice());
                    }
                    if !path.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case(ext)
                            || (ext == "jpg" && e.eq_ignore_ascii_case("jpeg"))
                    }) {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            format!("请使用 .{ext} 扩展名保存这张封面"),
                        ));
                    }
                    std::fs::write(path, bytes.as_slice())
                }))
            } else {
                None
            };
            let result = if let Some(task) = task {
                Some(task.await)
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(result) = result {
                    match result {
                        Ok(Ok(())) => this.show_toast("封面已保存", false, cx),
                        Ok(Err(e)) => this.show_toast(&format!("封面保存失败：{e}"), true, cx),
                        Err(_) => this.show_toast("封面保存任务退出", true, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn import_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.matching_busy || self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let selected = self.selected_library_path.clone();
        let dialog = folder_dialog::build(window).add_filter("封面图片", &["jpg", "jpeg", "png"]);
        cx.spawn(async move |this, cx| {
            let file = dialog.pick_file().await;
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if this.selected_library_path != selected {
                    return;
                }
                if let Some(file) = file {
                    let path = file.path().to_owned();
                    let task = this
                        .runtime
                        .spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
                            use anyhow::bail;
                            if std::fs::metadata(&path)?.len() > 10 * 1024 * 1024 {
                                bail!("封面不能超过 10 MiB")
                            }
                            let bytes = std::fs::read(path)?;
                            if !(bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                                || bytes.starts_with(&[0xff, 0xd8, 0xff]))
                            {
                                bail!("请选择有效的 JPEG 或 PNG 图片")
                            }
                            lofty::picture::Picture::from_reader(&mut std::io::Cursor::new(
                                &bytes,
                            ))?;
                            Ok(bytes)
                        });
                    cx.spawn(async move |this, cx| {
                        let result = task.await;
                        let _ = this.update(cx, |this, cx| {
                            if this.selected_library_path != selected {
                                return;
                            }
                            match result {
                                Ok(Ok(bytes)) => {
                                    this.set_draft_cover(Some(Arc::new(bytes)));
                                    this.library_fields[8] = true;
                                    this.field_sources[8] = None;
                                    this.status = "封面已加入草稿，写入后生效".into();
                                }
                                Ok(Err(e)) => this.status = e.to_string(),
                                Err(_) => this.status = "封面读取失败".into(),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl MusicDesk {
    pub(crate) fn render_cover_viewer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let side = (self.workspace_width - 80.)
            .min(self.workspace_height - 140.)
            .clamp(160., 700.);
        ui::modal_scrim("cover-viewer-overlay").child(ui::dialog_entrance(
            "cover-viewer-entrance",
            ui::dialog_panel()
                .relative()
                .children(ui::layout_probe("cover-viewer"))
                .w_full()
                .h_full()
                .max_w(px(1000.))
                .max_h(px(900.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_top_layer(cx)))
                .child(
                    div()
                        .flex_none()
                        .h(px(52.))
                        .px(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .border_b_1()
                        .border_color(ui::tokens::border_soft())
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(15.))
                                .line_height(px(21.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("封面预览"),
                        )
                        .child(ui::icon_button("cover-zoom-out", "minus", "缩小").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.cover_zoom = (this.cover_zoom / 1.25).max(0.25);
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .px(px(4.))
                                .text_size(px(12.))
                                .text_color(ui::tokens::text_secondary())
                                .child(format!("{:.0}%", self.cover_zoom * 100.)),
                        )
                        .child(
                            ui::icon_button(
                                "cover-zoom-fit",
                                "maximize",
                                format!(
                                    "恢复 100% 原始尺寸（当前 {:.0}%）",
                                    self.cover_zoom * 100.
                                ),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cover_zoom = 1.;
                                this.cover_scroll.set_offset(point(px(0.), px(0.)));
                                cx.notify();
                            })),
                        )
                        .child(ui::icon_button("cover-zoom-in", "plus", "放大").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.cover_zoom = (this.cover_zoom * 1.25).min(8.);
                                cx.notify();
                            }),
                        ))
                        .child(
                            ui::icon_button("cover-viewer-close", "x", "关闭预览").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.close_overlay(crate::overlays::Overlay::CoverViewer, cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                )
                .child(
                    div()
                        .id("cover-viewer-canvas")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_scroll()
                        .track_scroll(&self.cover_scroll)
                        .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                            if e.modifiers.control || e.modifiers.platform {
                                let delta = f32::from(e.delta.pixel_delta(window.line_height()).y);
                                this.cover_zoom = (this.cover_zoom
                                    * if delta > 0. { 1.12 } else { 1. / 1.12 })
                                .clamp(0.25, 8.);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .size(px(side * self.cover_zoom))
                                .min_w_full()
                                .min_h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when_some(self.draft_cover_image.clone(), |d, image| {
                                    d.child(
                                        img(image)
                                            .size(px(side * self.cover_zoom))
                                            .flex_none()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .px(px(20.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(ui::tokens::border_soft())
                        .child(label("Ctrl / Command + 滚轮缩放 · 滚动查看 · Esc 关闭")),
                ),
        ))
    }
}
