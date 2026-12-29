//! Full-height quiet.md-style workspace with one integrated 48px page header.

use crate::{
    MusicDesk, Page,
    preferences::SettingsPage,
    ui::{self, TitleBarExt},
};
use gpui::{prelude::*, *};

actions!(
    musicdesk,
    [
        ToggleSidebar,
        CloseSettings,
        SelectLibraryAll,
        ToggleCommandPalette,
        Quit
    ]
);

impl Render for MusicDesk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::DARK_MODE.store(self.dark_mode, std::sync::atomic::Ordering::Relaxed);
        let muted = ui::tokens::text_secondary();
        let ink = ui::tokens::text();
        let accent = ui::tokens::accent();
        let width = f32::from(window.bounds().size.width);
        let height = f32::from(window.bounds().size.height);
        #[cfg(all(windows, debug_assertions))]
        crate::smoke::record_window_geometry(window);
        if !self.background_mode {
            let maximized = window.is_maximized();
            self.settings.window_maximized = maximized;
            if !maximized
                && width.is_finite()
                && height.is_finite()
                && (820.0..=4096.0).contains(&width)
                && (560.0..=2160.0).contains(&height)
            {
                self.settings.window_width = Some(width.round());
                self.settings.window_height = Some(height.round());
            }
        }
        let sidebar_width = if self.settings.sidebar_open {
            crate::settings::sidebar_width(self.settings.sidebar_width, width)
        } else {
            0.
        };
        self.sidebar_actual_width = sidebar_width;
        self.workspace_width = width - sidebar_width;
        self.workspace_height = height - ui::HEADER_H;
        self.compact_layout = self.workspace_width < 760.;
        self.anim.sync(
            self.page as u8,
            self.workbench_page as u8,
            (self.editor_open, self.lyric_editor_open),
            self.lyric_mode as u8,
            self.settings_page as u8,
            self.workbench_action_tab.map(|t| t as u8),
            (
                self.settings.library_grid,
                self.settings.library_group_by_folder,
            ),
            self.search_source_menu_open,
            self.match_source_menu_open,
            self.library_menu.is_some(),
            self.workbench_ui.action_context_menu.is_some(),
        );
        let has_search_plugin = crate::plugins::has_music_search_plugin();
        let active_page = match self.page {
            Page::Search if !has_search_plugin => Page::Library,
            Page::Queue if !has_search_plugin && self.downloads.is_empty() => Page::Library,
            other => other,
        };
        let main = match active_page {
            Page::Search => self
                .render_search(cx, muted, ink, accent)
                .into_any_element(),
            Page::Queue => self.render_queue(cx).into_any_element(),
            Page::Library => self.render_library(cx, muted, ink).into_any_element(),
            Page::Workbench => self.render_workbench_page(window, cx),
            Page::Settings => self.render_preferences(cx).into_any_element(),
        };
        let main = ui::motion::page_transition("main-page-transition", self.anim.page_seq, main);
        div()
            .id("workspace")
            .track_focus(&self.focus_handle)
            .key_context("MusicDesk")
            .relative()
            .size_full()
            .flex()
            .font_family(if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Microsoft YaHei UI"
            })
            .text_color(ink)
            .text_size(px(13.))
            // The canvas adds its own tint over the shared root gradient.
            .bg(ui::tokens::sidebar_glass_bg())
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                if this.lyric_editor_open
                    && this.overlay_open(crate::overlays::Overlay::Calibration)
                    && matches!(event.keystroke.key.as_str(), "space" | "g")
                {
                    this.lyric_calibration.release();
                    cx.notify();
                    cx.stop_propagation();
                }
                if event.keystroke.key == "f8" {
                    this.finish_lyric_capture(window, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.lyric_timeline_move(event, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.library_drag_origin = None;
                    this.library_drag_active = false;
                    if this.audition_scrub_dragging {
                        this.commit_audition_scrub(cx);
                    }
                    if this.audition_volume_dragging {
                        this.audition_volume_dragging = false;
                        cx.notify();
                    }
                    this.lyric_timeline_release(window, cx);
                    if this.overlay_open(crate::overlays::Overlay::Calibration) {
                        this.lyric_calibration.release();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.library_drag_origin = None;
                    this.library_drag_active = false;
                    if this.audition_scrub_dragging {
                        this.commit_audition_scrub(cx);
                    }
                    if this.audition_volume_dragging {
                        this.audition_volume_dragging = false;
                        cx.notify();
                    }
                    this.lyric_timeline_release(window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.lyric_key(event, window, cx);
                this.library_menu_key(event, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLibraryAll, window, cx| {
                this.select_all_library(window, cx)
            }))
            .on_action(cx.listener(
                |this, action: &crate::library_workspace::LibraryCommand, window, cx| {
                    this.library_command(action, window, cx)
                },
            ))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, window, cx| {
                this.toggle_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSettings, _, cx| {
                this.dismiss_top_layer(cx);
            }))
            .on_action(cx.listener(
                |this, event: &crate::source_filter::ToggleSourceFilter, _, cx| {
                    if event.scope == 0 {
                        let keys: Vec<String> =
                            crate::source_filter::download_options(&this.settings)
                                .into_iter()
                                .map(|(key, _)| key)
                                .collect();
                        if event.key.is_empty() {
                            if this
                                .search_source_filter
                                .all_visible(keys.iter().map(String::as_str))
                            {
                                this.search_source_filter.hide_all(keys);
                            } else {
                                this.search_source_filter.reset();
                            }
                        } else {
                            this.search_source_filter.toggle(&event.key);
                        }
                    } else {
                        let capability = match this.match_scope {
                            crate::workspace::MatchScope::Single(8) => "searchCovers",
                            crate::workspace::MatchScope::Single(3) => "getLyrics",
                            _ => "searchSongs",
                        };
                        let keys: Vec<String> =
                            crate::source_filter::tag_options(capability, &this.settings)
                                .into_iter()
                                .map(|(key, _)| key)
                                .collect();
                        if event.key.is_empty() {
                            if this
                                .match_source_filter
                                .all_visible(keys.iter().map(String::as_str))
                            {
                                this.match_source_filter.hide_all(keys);
                            } else {
                                this.match_source_filter.reset();
                            }
                        } else {
                            this.match_source_filter.toggle(&event.key);
                        }
                        this.refresh_visible_candidates();
                    }
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchCreateTemplateFlow, window, cx| {
                    this.workbench_create_template_flow(event.template_index, window, cx)
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchAddAction, window, cx| {
                    this.workbench_add_selected_action(event, window, cx)
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetActionInputKind, window, cx| {
                    this.workbench_set_action_input_kind(event.index, event.kind, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchBindEdge, window, cx| {
                    this.workbench_connect_edge(
                        &event.flow_id,
                        &event.from_step_id,
                        &event.from_output,
                        &event.to_step_id,
                        &event.to_input,
                        window,
                        cx,
                    );
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetActionOutputKind, window, cx| {
                    this.workbench_set_action_output_kind(event.index, event.kind, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetFlowInputKind, _, cx| {
                    this.workbench_set_flow_input_kind(event.index, event.kind, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::input_defaults::SetInputDefault, window, cx| {
                    this.workbench_set_input_default(event, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetFilePolicy, _, cx| {
                    this.workbench_set_file_policy(event, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetTrigger, _, cx| {
                    this.workbench_set_trigger(event, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchToggleFlowInputRequired, _, cx| {
                    this.workbench_toggle_flow_input_required(event.index, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchRemoveFlowInput, _, cx| {
                    this.workbench_remove_flow_input(event.index, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetActionKind, window, cx| {
                    this.workbench_set_action_kind(event.kind, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetActionTarget, _, cx| {
                    this.workbench_action_target = event.target;
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchAssetSort, _, cx| {
                    if this.workbench_asset_sort == *event {
                        return;
                    }
                    this.workbench_asset_sort = *event;
                    this.workbench_file_rows = None;
                    this.scrollers
                        .workbench
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetSortDirection, _, cx| {
                    if this.workbench_asset_sort_descending == event.descending {
                        return;
                    }
                    this.workbench_asset_sort_descending = event.descending;
                    this.workbench_file_rows = None;
                    this.scrollers
                        .workbench
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetChoice, window, cx| {
                    this.workbench_set_choice(&event.input_id, &event.value, window, cx)
                },
            ))
            .on_action(cx.listener(
                |this,
                 event: &crate::workbench::flow_editor::WorkbenchInsertTemplateVariable,
                 window,
                 cx| {
                    this.workbench_insert_template_variable(event, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workspace::LibraryHealthAction, _, cx| {
                    use crate::library_health::HealthFilter;
                    match event.index {
                        0..=4 => {
                            let filters = [
                                HealthFilter::All,
                                HealthFilter::MissingCover,
                                HealthFilter::MissingLyrics,
                                HealthFilter::MissingArtistOrAlbum,
                                HealthFilter::Duplicates,
                            ];
                            if this.library_health_filter == filters[event.index] {
                                return;
                            }
                            this.library_health_filter = filters[event.index];
                            this.scrollers
                                .library
                                .scroll_to_item(0, ScrollStrategy::Top);
                            this.refresh_library_view(cx);
                            cx.notify();
                        }
                        5 => {
                            this.selected_paths = this
                                .library_duplicate_groups
                                .iter()
                                .flat_map(|g| g.redundant.iter().cloned())
                                .collect();
                            this.library_batch = true;
                            let count = this.selected_paths.len();
                            this.show_toast(
                                &format!(
                                    "已选中 {count} 首建议清理的重复曲目（已保留无损/高码率版本）"
                                ),
                                false,
                                cx,
                            );
                            cx.notify();
                        }
                        _ => {}
                    }
                },
            ))
            .on_action(
                cx.listener(|this, event: &crate::workspace::LibraryOrdering, _, cx| {
                    let previous = (
                        this.settings.library_sort,
                        this.settings.library_sort_descending,
                    );
                    match event.index {
                        0..=6 => {
                            this.settings.library_sort =
                                crate::settings::LibrarySort::ALL[event.index].0
                        }
                        7 => this.settings.library_sort_descending = false,
                        8 => this.settings.library_sort_descending = true,
                        _ => {}
                    }
                    if previous
                        == (
                            this.settings.library_sort,
                            this.settings.library_sort_descending,
                        )
                    {
                        return;
                    }
                    this.scrollers
                        .library
                        .scroll_to_item(0, ScrollStrategy::Top);
                    this.persist_view_preferences(cx);
                    this.refresh_library_view(cx);
                }),
            )
            .when(self.settings.sidebar_open, |d| {
                d.child(self.workspace_sidebar(window, cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(ui::tokens::canvas_glass_bg())
                    .when(
                        ui::template_tokens::glass_scope() != crate::backdrop::GlassScope::Off
                            && self.settings.sidebar_open,
                        |d| d.border_l_1().border_color(ui::tokens::border()),
                    )
                    .child(self.page_header(window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .w_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(main),
                    )
                    .children(self.render_audition_bar(cx)),
            )
            .children(ui::layout_probe("window"))
            // Same top edge as the page and sidebar, without an additional title bar.
            .children(ui::window_controls(window))
            .when(self.settings.sidebar_open, |d| {
                d.child(self.sidebar_resize_handle(sidebar_width, cx))
            })
            .when(self.sidebar_drag, |d| {
                d.child(self.sidebar_resize_overlay(cx))
            })
            .when(self.audition_scrub_dragging, |d| {
                d.child(self.render_audition_scrub_overlay(cx))
            })
            .when(self.audition_volume_dragging, |d| {
                d.child(self.render_audition_volume_overlay(cx))
            })
            .children(self.workbench_resize_overlay(cx))
            .children(self.render_library_menu(cx))
            .children(self.render_source_context_menu(cx))
            .children(
                self.render_update_ready_toast(cx).map(|el| {
                    deferred(el).with_priority(ui::overlays::OVERLAY_PRIORITY_UPDATE_TOAST)
                }),
            )
            .children(
                self.render_overlays(cx)
                    .into_iter()
                    .map(|el| deferred(el).with_priority(ui::overlays::OVERLAY_PRIORITY_MODAL)),
            )
            .children(
                self.toast
                    .as_ref()
                    .and_then(|text| {
                        ui::toast(
                            text.clone().into(),
                            self.toast_error,
                            self.toast_started,
                            window,
                        )
                    })
                    .map(|el| {
                        deferred(el).with_priority(ui::overlays::OVERLAY_PRIORITY_TOAST_STACK)
                    }),
            )
    }
}

impl MusicDesk {
    fn render_update_ready_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let crate::update::UpdateState::Ready { info, .. } = &self.updater.state else {
            return None;
        };
        if self.update_ready_toast_dismissed.as_deref() == Some(info.version.as_str()) {
            return None;
        }
        let version = info.version.clone();
        let bottom_offset = if self.toast.is_some() { 64. } else { 20. };
        Some(
            ui::overlays::occlude_surface(ui::components::elevated_surface(div()))
                .id("update-ready-toast")
                .absolute()
                .right(px(20.))
                .bottom(px(bottom_offset))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui::tokens::text())
                                .child(format!("v{} 已下载就绪", info.version)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(ui::tokens::text_secondary())
                                .child("重启即可完成更新"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            ui::primary_button("update-toast-restart", "refresh-cw", "立即重启")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_app_update(cx);
                                })),
                        )
                        .child(
                            ui::icon_button("update-toast-later", "x", "稍后提醒").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.update_ready_toast_dismissed = Some(version.clone());
                                    cx.notify();
                                }),
                            ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn sidebar_resize_handle(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(width - 4.))
            .w(px(8.))
            .cursor(CursorStyle::ResizeLeftRight)
            .children(ui::layout_probe("sidebar-resize"))
            .group("sidebar-resize")
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(3.))
                    .w(px(2.))
                    .group_hover("sidebar-resize", |s| s.bg(ui::tokens::accent_line())),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.sidebar_drag = true;
                    cx.notify();
                }),
            )
    }
    fn sidebar_resize_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        deferred(
            div()
                .id("sidebar-resize-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.sidebar_drag = false;
                        this.persist_view_preferences(cx);
                        return;
                    }
                    this.settings.sidebar_width = crate::settings::sidebar_width(
                        f32::from(event.position.x),
                        f32::from(window.bounds().size.width),
                    );
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.sidebar_drag = false;
                        this.persist_view_preferences(cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.sidebar_drag = false;
                        this.persist_view_preferences(cx);
                    }),
                ),
        )
        .with_priority(ui::overlays::OVERLAY_PRIORITY_DRAG_AND_POPOVER)
    }
    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar_open = !self.settings.sidebar_open;
        self.persist_view_preferences(cx);
    }

    fn macos_leading_inset(window: &Window) -> f32 {
        if cfg!(target_os = "macos") && !window.is_fullscreen() {
            ui::MACOS_TRAFFIC_LIGHT_INSET
        } else {
            18.
        }
    }

    /// quiet.md-style header update pill:
    /// - `Available`: "更新" (click to download)
    /// - `Downloading`: fixed-width capsule filled left-to-right behind a live moving wave (`ui::wave_fill`)
    /// - `Ready`: "重启更新" (click to restart and install)
    /// - `Installing`: "即将更新"
    fn header_update_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::update::UpdateState;
        let (label, tip, fill, busy, action): (SharedString, SharedString, Option<f32>, bool, u8) =
            match &self.updater.state {
                UpdateState::Available(info) => (
                    "更新".into(),
                    format!(
                        "下载 MusicDesk v{} · {}",
                        info.version,
                        info.download_label()
                    )
                    .into(),
                    None,
                    false,
                    1,
                ),
                UpdateState::Downloading {
                    info,
                    downloaded,
                    total,
                } => {
                    let ratio = if *total > 0 {
                        (*downloaded as f32 / *total as f32).clamp(0., 1.)
                    } else {
                        0.08
                    };
                    (
                        format!("{:.0}%", ratio * 100.).into(),
                        format!("正在下载 v{} · {}", info.version, info.download_label()).into(),
                        Some(ratio.max(0.06)),
                        true,
                        0,
                    )
                }
                UpdateState::Ready { info, .. } => (
                    "重启更新".into(),
                    format!("重启后更新到 v{}", info.version).into(),
                    None,
                    false,
                    2,
                ),
                UpdateState::Installing(info) => (
                    "即将更新".into(),
                    format!("MusicDesk 退出后安装 v{}", info.version).into(),
                    None,
                    true,
                    0,
                ),
                _ => return None,
            };
        Some(
            div()
                .id("update-pill")
                .no_drag()
                .flex_shrink(1.)
                .min_w_0()
                .h(px(24.))
                .px(px(10.))
                .relative()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .when(!busy, |d| {
                    d.cursor_pointer()
                        .bg(ui::tokens::accent())
                        .text_color(ui::tokens::accent_fg())
                        .hover(|style| style.opacity(0.9))
                })
                .when(busy, |d| {
                    d.bg(ui::tokens::subtle())
                        .text_color(ui::tokens::text_secondary())
                })
                // Downloading: fixed width (no jitter as digits change), filled left-to-right behind a moving wave.
                .when_some(fill, |d, f| {
                    d.w(px(56.)).child(ui::wave_fill(
                        f,
                        Hsla::from(ui::tokens::accent()).opacity(0.22),
                    ))
                })
                .child(div().relative().min_w_0().truncate().child(label))
                .tooltip(move |_, cx| {
                    let text = tip.clone();
                    cx.new(|_| gpui_component::tooltip::Tooltip::new(text))
                        .into()
                })
                .when(action != 0, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| match action {
                        1 => this.download_app_update(cx),
                        2 => this.install_app_update(cx),
                        _ => {}
                    }))
                })
                .into_any_element(),
        )
    }

    fn header_navigation(&self, cx: &mut Context<Self>) -> Div {
        let open = self.settings.sidebar_open;
        let shortcut = if cfg!(target_os = "macos") {
            "⌘\\"
        } else {
            "Ctrl+\\"
        };
        let palette_shortcut = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };
        let palette_open = self.overlay_open(crate::overlays::Overlay::CommandPalette);
        let palette_button = ui::components::icon_button_frame(
            div().id("open-command-palette"),
            "search",
            palette_open,
        )
        .no_drag()
        .when(!palette_open, |button| {
            button.tooltip(ui::components::tooltip_badge(format!(
                "快捷命令与搜索 · {palette_shortcut}"
            )))
        })
        .on_click(cx.listener(|this, _, window, cx| this.toggle_command_palette(window, cx)));
        if open {
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            img(ui::app_icon_image())
                                .size(px(18.))
                                .flex_none()
                                .rounded(px(4.))
                                .object_fit(ObjectFit::Contain),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::tokens::text())
                                .child("MusicDesk"),
                        )
                        .children(self.header_update_pill(cx)),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(palette_button)
                        .child(
                            ui::icon_button(
                                "toggle-sidebar",
                                "panel-left-close",
                                format!("收起侧栏 · {shortcut}"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                        ),
                );
        }
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                ui::app_icon_hover_button(
                    "toggle-sidebar",
                    "panel-left-open",
                    format!("展开侧栏 · {shortcut}"),
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(palette_button)
            .child({
                let has_search = crate::plugins::has_music_search_plugin();
                ui::icon_button(
                    "go-home",
                    "home",
                    if has_search {
                        "返回音乐搜索"
                    } else {
                        "返回本地曲库"
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_page(
                        if has_search {
                            Page::Search
                        } else {
                            Page::Library
                        },
                        cx,
                    );
                }))
            })
            .children(self.header_update_pill(cx))
    }

    fn page_header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let leading = if !self.settings.sidebar_open {
            Self::macos_leading_inset(window)
        } else {
            18.
        };
        div()
            .h(px(ui::HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(leading))
            .pr(px(if cfg!(target_os = "macos") {
                18.
            } else {
                ui::WINDOW_CONTROLS_INSET
            }))
            .title_bar()
            .when(!self.settings.sidebar_open, |d| {
                d.child(self.header_navigation(cx))
            })
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::tokens::text_secondary())
                    .child(match self.page {
                        Page::Search if crate::plugins::has_music_search_plugin() => "音乐搜索",
                        Page::Search => "本地曲库",
                        Page::Queue
                            if crate::plugins::has_music_search_plugin()
                                || !self.downloads.is_empty() =>
                        {
                            "下载队列"
                        }
                        Page::Queue => "本地曲库",
                        Page::Library => "本地曲库",
                        Page::Workbench => "工作台",
                        Page::Settings => "设置",
                    }),
            )
            .when(
                self.page == Page::Settings && !self.settings.sidebar_open,
                |d| {
                    d.child(
                        ui::icon_button("settings-back-header", "arrow-left", "返回")
                            .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx))),
                    )
                },
            )
            .child(div().flex_1())
            .child({
                let attention = crate::packages::count_pending_attention();
                let tip = if attention > 0 {
                    format!("导入扩展包 / 订阅（{attention} 项订阅待处理）")
                } else {
                    "导入扩展包 / 订阅".into()
                };
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .when(
                        self.page != Page::Settings && !self.settings.sidebar_open,
                        |d| {
                            d.child(
                                ui::icon_button("open-settings-header", "settings", "设置")
                                    .relative()
                                    .children(ui::layout_probe("open-settings-header"))
                                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                            )
                        },
                    )
                    .child(
                        Self::bulk_export_button("header-bulk-export", cx)
                            .relative()
                            .children(ui::layout_probe("header-bulk-export")),
                    )
                    .child(
                        ui::icon_button("header-unified-import", "package-plus", tip)
                            .relative()
                            .children(ui::layout_probe("header-unified-import"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_unified_import(window, cx);
                            }))
                            .when(attention > 0, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(4.))
                                        .right(px(4.))
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(ui::tokens::accent()),
                                )
                            }),
                    )
            })
    }

    fn workspace_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let leading = Self::macos_leading_inset(window);
        let settings = self.page == Page::Settings;
        let glass = ui::template_tokens::glass_scope() != crate::backdrop::GlassScope::Off;
        let section_fg = ui::tokens::text_secondary();
        let sidebar = div()
            .relative()
            .w(px(self.sidebar_actual_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .when(glass, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(ui::tokens::glass_highlight()),
                )
            })
            .child(
                div()
                    .h(px(ui::HEADER_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl(px(leading))
                    .pr(px(12.))
                    .title_bar()
                    .child(self.header_navigation(cx)),
            )
            .child(
                div()
                    .px(px(14.))
                    .pt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .h(px(ui::metrics::CONTROL_H))
                            .flex_none()
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(section_fg)
                            .child(if settings { "设置" } else { "我的音乐" }),
                    )
                    .when(settings, |d| {
                        d.children(SettingsPage::visible_pages().into_iter().map(|page| {
                            ui::nav_item(
                                page.title(),
                                page.icon(),
                                page.title(),
                                self.settings_page.parent() == page,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.navigate_settings(page, cx);
                                },
                            ))
                        }))
                    })
                    .when(!settings, |d| {
                        let has_search = crate::plugins::has_music_search_plugin();
                        let show_queue = has_search || !self.downloads.is_empty();
                        let mut nav_items: Vec<(Page, &'static str, &'static str)> = Vec::new();
                        if has_search {
                            nav_items.push((Page::Search, "search", "音乐搜索"));
                        }
                        if show_queue {
                            nav_items.push((Page::Queue, "download", "下载队列"));
                        }
                        nav_items.push((Page::Library, "library", "本地曲库"));
                        nav_items.push((Page::Workbench, "blocks", "工作台"));
                        d.children(nav_items.into_iter().map(|(page, icon, label)| {
                            ui::nav_item(label, icon, label, self.page == page)
                                .when(
                                    page == Page::Queue
                                        && crate::download::active_count(&self.downloads) > 0,
                                    |d| {
                                        d.child(div().flex_1()).child(
                                            div()
                                                .mr(px(6.))
                                                .text_size(px(11.))
                                                .text_color(section_fg)
                                                .child(
                                                    crate::download::active_count(&self.downloads)
                                                        .to_string(),
                                                ),
                                        )
                                    },
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.focus_handle.focus(window, cx);
                                    this.switch_page(page, cx);
                                    if page == Page::Workbench {
                                        this.workbench_asset_metadata.clear();
                                        this.workbench_refresh_asset_metadata(cx);
                                        this.workbench_load_run_history(cx);
                                    }
                                    cx.notify();
                                }))
                        }))
                    }),
            )
            .child(div().flex_1());

        sidebar.child(div().px(px(14.)).pt(px(6.)).pb(px(10.)).child(if settings {
            ui::nav_item("settings-back", "arrow-left", "返回主界面", false)
                .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx)))
                .into_any_element()
        } else {
            ui::nav_item("open-settings", "settings", "设置", false)
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx)))
                .into_any_element()
        }))
    }
}
