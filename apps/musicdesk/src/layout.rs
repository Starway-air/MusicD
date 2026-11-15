//! Full-height quiet.md-style workspace with one integrated 48px page header.

use crate::{
    MusicDesk, Page,
    preferences::SettingsPage,
    theme_color, theme_rgba,
    ui::{self, TitleBarExt},
};
use gpui::{prelude::*, *};

actions!(musicdesk, [ToggleSidebar, CloseSettings, SelectLibraryAll]);

/// Which layer one Escape press dismisses. Order is the visual stacking order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OverlayKind {
    LibraryFolders,
    CoverViewer,
    Calibration,
    LyricGesture,
    LibraryMenu,
    SidebarDrag,
    SettingsSubpage,
    MatchPicker,
    LibrarySelection,
    WorkbenchSelection,
    SettingsPage,
}

/// Snapshot of which dismissible layers are currently present.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct OverlayPresence {
    pub library_folders: bool,
    pub cover_viewer: bool,
    pub calibration: bool,
    pub lyric_gesture: bool,
    pub library_menu: bool,
    pub sidebar_drag: bool,
    pub settings_subpage: bool,
    pub match_picker: bool,
    pub library_selection: bool,
    pub workbench_selection: bool,
    pub settings_page: bool,
}

/// Pure ordering: the first present layer wins, topmost first.
pub(crate) fn top_overlay(presence: &OverlayPresence) -> Option<OverlayKind> {
    use OverlayKind::*;
    let ordered = [
        (presence.library_folders, LibraryFolders),
        (presence.cover_viewer, CoverViewer),
        (presence.calibration, Calibration),
        (presence.lyric_gesture, LyricGesture),
        (presence.library_menu, LibraryMenu),
        (presence.sidebar_drag, SidebarDrag),
        (presence.settings_subpage, SettingsSubpage),
        (presence.match_picker, MatchPicker),
        (presence.library_selection, LibrarySelection),
        (presence.workbench_selection, WorkbenchSelection),
        (presence.settings_page, SettingsPage),
    ];
    ordered
        .into_iter()
        .find_map(|(present, kind)| present.then_some(kind))
}

impl Render for MusicDesk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::DARK_MODE.store(self.dark_mode, std::sync::atomic::Ordering::Relaxed);
        let muted = theme_color(0x85878c, 0x929599);
        let ink = theme_color(0x25272b, 0xf1f2f3);
        let accent = theme_color(0x3a85f7, 0x80aef9);
        let width = f32::from(window.bounds().size.width);
        let sidebar_width = if self.settings.sidebar_open {
            crate::settings::sidebar_width(self.settings.sidebar_width, width)
        } else {
            0.
        };
        self.sidebar_actual_width = sidebar_width;
        self.workspace_width = width - sidebar_width;
        self.workspace_height = f32::from(window.bounds().size.height) - ui::HEADER_H;
        self.compact_layout = self.workspace_width < 760.;
        let main = match self.page {
            Page::Search => self
                .render_search(cx, muted, ink, accent)
                .into_any_element(),
            Page::Queue => self.render_queue(cx).into_any_element(),
            Page::Library => self.render_library(cx, muted, ink).into_any_element(),
            Page::Workbench => self.render_workbench(cx).into_any_element(),
            Page::Settings => self.render_preferences(cx).into_any_element(),
        };
        div()
            .id("workspace")
            .track_focus(&self.focus_handle)
            .key_context("MusicDesk")
            .relative()
            .size_full()
            .flex()
            .font_family("Segoe UI")
            .text_color(ink)
            .text_size(px(13.))
            // Paint the glass tint once. The sidebar itself has no extra background.
            .bg(if self.settings.glass_sidebar {
                theme_rgba(0xf6f7f9fa, 0x202226d8)
            } else {
                theme_rgba(0xedeef0ff, 0x252629ff)
            })
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                if this.lyric_editor_open
                    && this.lyric_calibration_open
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
                    this.lyric_timeline_release(window, cx);
                    if this.lyric_calibration_open {
                        this.lyric_calibration.release();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.lyric_timeline_release(window, cx)),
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
            .on_action(cx.listener(|this, _: &CloseSettings, _, cx| {
                // One ordered predicate decides which layer Escape dismisses.
                let Some(top) = top_overlay(&this.overlay_presence()) else {
                    return;
                };
                match top {
                    OverlayKind::LibraryFolders => {
                        this.library_folders_dialog_open = false;
                        cx.notify();
                    }
                    OverlayKind::CoverViewer => {
                        this.cover_viewer = false;
                        cx.notify();
                    }
                    OverlayKind::Calibration => this.close_lyric_calibration(cx),
                    OverlayKind::LyricGesture => {
                        this.lyric_output_intent = None;
                        this.cancel_timeline_drag();
                        cx.notify();
                    }
                    OverlayKind::LibraryMenu => {
                        this.library_menu = None;
                        cx.notify();
                    }
                    OverlayKind::SidebarDrag => {
                        this.sidebar_drag = false;
                        this.persist_preferences(cx);
                    }
                    OverlayKind::SettingsSubpage => {
                        this.navigate_settings(this.settings_page.parent(), cx);
                    }
                    OverlayKind::MatchPicker => {
                        this.match_picker_open = false;
                        cx.notify();
                    }
                    OverlayKind::LibrarySelection => {
                        this.library_batch = false;
                        this.selected_paths.clear();
                        cx.notify();
                    }
                    OverlayKind::WorkbenchSelection => {
                        this.workbench_selected_assets.clear();
                        this.workbench_selection_anchor = None;
                        cx.notify();
                    }
                    OverlayKind::SettingsPage => this.close_settings(cx),
                }
            }))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchAddAction, window, cx| {
                    this.workbench_add_selected_action(event.index, event.insert_at, window, cx)
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetActionInputKind, _, cx| {
                    this.workbench_set_action_input_kind(event.index, event.kind, cx)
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
                    this.workbench_asset_sort = *event;
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetSortDirection, _, cx| {
                    this.workbench_asset_sort_descending = event.descending;
                    cx.notify();
                },
            ))
            .on_action(cx.listener(
                |this, event: &crate::workbench::WorkbenchSetChoice, window, cx| {
                    this.workbench_set_choice(&event.input_id, &event.value, window, cx)
                },
            ))
            .on_action(
                cx.listener(|this, event: &crate::workspace::LibraryOrdering, _, cx| {
                    match event.index {
                        0..=6 => {
                            this.settings.library_sort =
                                crate::settings::LibrarySort::ALL[event.index].0
                        }
                        7 => this.settings.library_sort_descending = false,
                        8 => this.settings.library_sort_descending = true,
                        _ => {}
                    }
                    this.persist_preferences(cx);
                }),
            )
            .when(self.settings.sidebar_open, |d| {
                d.child(self.workspace_sidebar(cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(ui::tokens::canvas())
                    .child(self.page_header(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .child(main),
                    ),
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
            .children(self.render_library_menu(cx))
            .children(self.toast.as_ref().and_then(|text| {
                ui::toast(
                    text.clone().into(),
                    self.toast_error,
                    self.toast_started,
                    window,
                )
            }))
    }
}

impl MusicDesk {
    /// Non-mutating snapshot used by `top_overlay` so Escape order has one source.
    fn overlay_presence(&self) -> OverlayPresence {
        let settings_page = self.page == Page::Settings;
        OverlayPresence {
            library_folders: self.library_folders_dialog_open,
            cover_viewer: self.cover_viewer,
            calibration: self.lyric_calibration_open,
            lyric_gesture: self.lyric_output_intent.is_some() || self.timeline_drag_active(),
            library_menu: self.library_menu.is_some(),
            sidebar_drag: self.sidebar_drag,
            settings_subpage: settings_page && self.settings_page.parent() != self.settings_page,
            match_picker: self.match_picker_open,
            library_selection: self.page == Page::Library
                && !self.editor_open
                && !self.lyric_editor_open
                && !self.matching_busy,
            workbench_selection: self.page == Page::Workbench
                && !self.workbench_selected_assets.is_empty(),
            settings_page,
        }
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
            .group("sidebar-resize")
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(3.))
                    .w(px(2.))
                    .group_hover("sidebar-resize", |s| {
                        s.bg(theme_rgba(0x3a85f766, 0x80aef966))
                    }),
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
                        this.persist_preferences(cx);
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
                        this.persist_preferences(cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.sidebar_drag = false;
                        this.persist_preferences(cx);
                    }),
                ),
        )
        .with_priority(4)
    }
    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar_open = !self.settings.sidebar_open;
        if let Err(error) = crate::settings::save_settings(&self.settings) {
            self.status = format!("保存侧栏设置失败：{error}");
        }
        cx.notify();
    }

    fn header_navigation(&self, cx: &mut Context<Self>) -> Div {
        let open = self.settings.sidebar_open;
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                ui::icon_button(
                    "toggle-sidebar",
                    if open {
                        "panel-left-close"
                    } else {
                        "panel-left-open"
                    },
                    if open {
                        "收起侧栏 · Ctrl+\\"
                    } else {
                        "展开侧栏 · Ctrl+\\"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .when(!open, |d| {
                d.child(
                    ui::icon_button("go-home", "home", "返回音乐搜索").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.page = Page::Search;
                            cx.notify();
                        },
                    )),
                )
            })
    }

    fn page_header(&self, cx: &mut Context<Self>) -> Div {
        div()
            .h(px(ui::HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(18.))
            .pr(px(if cfg!(target_os = "macos") { 18. } else { 180. }))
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
                        Page::Search => "音乐搜索",
                        Page::Queue => "下载队列",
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
            .when(
                self.page != Page::Settings && !self.settings.sidebar_open,
                |d| {
                    d.child(
                        ui::icon_button("open-settings-header", "settings", "设置")
                            .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                    )
                },
            )
    }

    fn workspace_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let settings = self.page == Page::Settings;
        let sidebar = div()
            .w(px(self.sidebar_actual_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(ui::HEADER_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(18.))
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
                    .when(settings, |d| {
                        d.child(
                            div()
                                .h(px(34.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme_color(0x737477, 0x9c9fa0))
                                .child("设置"),
                        )
                        .children(SettingsPage::ALL.into_iter().map(|page| {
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
                        d.child(
                            div()
                                .h(px(34.))
                                .pt(px(6.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme_color(0x85878c, 0x929599))
                                .child("我的音乐"),
                        )
                        .children(
                            [
                                (Page::Search, "search", "音乐搜索"),
                                (Page::Queue, "download", "下载队列"),
                                (Page::Library, "library", "本地曲库"),
                                (Page::Workbench, "blocks", "工作台"),
                            ]
                            .into_iter()
                            .map(|(page, icon, label)| {
                                ui::nav_item(label, icon, label, self.page == page)
                                    .when(
                                        page == Page::Queue
                                            && crate::download::active_count(&self.downloads) > 0,
                                        |d| {
                                            d.child(div().flex_1()).child(
                                                div()
                                                    .mr(px(6.))
                                                    .text_size(px(11.))
                                                    .text_color(theme_color(0x85878c, 0x929599))
                                                    .child(
                                                        crate::download::active_count(
                                                            &self.downloads,
                                                        )
                                                        .to_string(),
                                                    ),
                                            )
                                        },
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.page = page;
                                        if page == Page::Workbench {
                                            this.workbench_asset_metadata.clear();
                                            this.workbench_refresh_asset_metadata(cx);
                                        }
                                        cx.notify();
                                    }))
                            }),
                        )
                    }),
            )
            .child(div().flex_1());

        sidebar.child(div().px(px(14.)).pt(px(6.)).pb(px(10.)).child(if settings {
            ui::nav_item("settings-back", "arrow-left", "返回", false)
                .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx)))
                .into_any_element()
        } else {
            ui::nav_item("open-settings", "settings", "设置", false)
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx)))
                .into_any_element()
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::{OverlayKind, OverlayPresence, top_overlay};

    #[test]
    fn escape_dismisses_the_topmost_present_layer() {
        assert_eq!(top_overlay(&OverlayPresence::default()), None);
        let presence = OverlayPresence {
            library_folders: true,
            cover_viewer: true,
            ..Default::default()
        };
        assert_eq!(top_overlay(&presence), Some(OverlayKind::LibraryFolders));
        let presence = OverlayPresence {
            settings_page: true,
            settings_subpage: true,
            ..Default::default()
        };
        assert_eq!(top_overlay(&presence), Some(OverlayKind::SettingsSubpage));
        let presence = OverlayPresence {
            settings_page: true,
            ..Default::default()
        };
        assert_eq!(top_overlay(&presence), Some(OverlayKind::SettingsPage));
        let presence = OverlayPresence {
            library_selection: true,
            workbench_selection: true,
            ..Default::default()
        };
        assert_eq!(top_overlay(&presence), Some(OverlayKind::LibrarySelection));
        let presence = OverlayPresence {
            lyric_gesture: true,
            ..Default::default()
        };
        assert_eq!(top_overlay(&presence), Some(OverlayKind::LyricGesture));
    }
}
