//! Global Ctrl+K / Cmd+K command palette for instant navigation, workflow launch, and track search.
use gpui_component::scroll::ScrollableElement;

use crate::{MusicDesk, Page, overlays::Overlay, preferences::SettingsPage, ui};
use gpui::{prelude::*, *};
use std::path::PathBuf;

#[derive(Clone)]
enum PaletteAction {
    NavigatePage(Page),
    OpenSettings(SettingsPage),
    RunWorkflow(String),
    OpenTrack(PathBuf),
}

#[derive(Clone)]
struct PaletteItem {
    icon: &'static str,
    title: String,
    subtitle: String,
    badge: &'static str,
    action: PaletteAction,
}

fn fuzzy_matches(query: &str, haystack: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let h = haystack.to_lowercase();
    query
        .split_whitespace()
        .all(|token| h.contains(&token.to_lowercase()))
}

impl MusicDesk {
    pub(crate) fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.is_open(Overlay::CommandPalette) {
            self.close_overlay(Overlay::CommandPalette, cx);
            return;
        }
        self.command_palette_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.open_overlay(Overlay::CommandPalette, cx);
        let focus = self.command_palette_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn command_palette_items(&self, query: &str) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        let q = query.trim();

        // 1. Navigation & Settings shortcuts
        let nav_entries: &[(&'static str, &str, &str, PaletteAction)] = &[
            (
                "library",
                "本地曲库",
                "查看与管理本地音乐文件",
                PaletteAction::NavigatePage(Page::Library),
            ),
            (
                "search",
                "音乐搜索",
                "通过已启用音源插件在线搜歌",
                PaletteAction::NavigatePage(Page::Search),
            ),
            (
                "download",
                "下载队列",
                "查看下载进度与重试任务",
                PaletteAction::NavigatePage(Page::Queue),
            ),
            (
                "zap",
                "自动化工作台",
                "批量处理、歌单下载与流程编排",
                PaletteAction::NavigatePage(Page::Workbench),
            ),
            (
                "settings",
                "设置 · 通用",
                "更新、关闭行为与常规选项",
                PaletteAction::OpenSettings(SettingsPage::General),
            ),
            (
                "plug",
                "设置 · 扩展包",
                "管理音源插件、动作与流程包",
                PaletteAction::OpenSettings(SettingsPage::Plugins),
            ),
            (
                "tags",
                "设置 · 标签与歌词",
                "配置自动匹配字段、歌词繁转简与去头行",
                PaletteAction::OpenSettings(SettingsPage::Tags),
            ),
            (
                "audio-lines",
                "设置 · 歌词来源",
                "配置歌词搜索来源与优先级顺序",
                PaletteAction::OpenSettings(SettingsPage::LyricSources),
            ),
            (
                "sparkles",
                "设置 · AI 模型",
                "配置内置工作台 AI 智能体模型",
                PaletteAction::OpenSettings(SettingsPage::AiModels),
            ),
        ];
        let has_search = crate::plugins::has_music_search_plugin();
        for (icon, title, subtitle, action) in nav_entries {
            if !has_search
                && (matches!(action, PaletteAction::NavigatePage(Page::Search))
                    || (self.downloads.is_empty()
                        && matches!(action, PaletteAction::NavigatePage(Page::Queue))))
            {
                continue;
            }
            if fuzzy_matches(q, &format!("{title} {subtitle}")) {
                items.push(PaletteItem {
                    icon,
                    title: (*title).to_owned(),
                    subtitle: (*subtitle).to_owned(),
                    badge: "页面",
                    action: action.clone(),
                });
            }
        }

        // 2. Workbench workflows
        for flow in &self.workbench_state.workflows {
            if fuzzy_matches(q, &flow.name) {
                items.push(PaletteItem {
                    icon: "play",
                    title: flow.name.clone(),
                    subtitle: format!("{} 个步骤 · 直接运行", flow.steps.len()),
                    badge: "流程",
                    action: PaletteAction::RunWorkflow(flow.id.clone()),
                });
            }
        }

        // 3. Local library tracks (only show top matches so the list stays snappy)
        let track_limit = if q.is_empty() { 6 } else { 14 };
        let mut matched_tracks = 0usize;
        for path in &self.library_paths {
            if matched_tracks >= track_limit {
                break;
            }
            let Some(track) = self.library_cache.get(path) else {
                continue;
            };
            let title = if track.metadata.title.trim().is_empty() {
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                track.metadata.title.clone()
            };
            let hay = format!("{title} {} {}", track.metadata.artist, track.metadata.album);
            if fuzzy_matches(q, &hay) {
                let mut sub = Vec::new();
                if !track.metadata.artist.trim().is_empty() {
                    sub.push(track.metadata.artist.clone());
                }
                if !track.metadata.album.trim().is_empty() {
                    sub.push(track.metadata.album.clone());
                }
                items.push(PaletteItem {
                    icon: "music-2",
                    title,
                    subtitle: if sub.is_empty() {
                        path.display().to_string()
                    } else {
                        sub.join(" · ")
                    },
                    badge: "曲目",
                    action: PaletteAction::OpenTrack(path.clone()),
                });
                matched_tracks += 1;
            }
        }

        items
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(Overlay::CommandPalette, cx);
        match action {
            PaletteAction::NavigatePage(page) => {
                self.switch_page(page, cx);
            }
            PaletteAction::OpenSettings(subpage) => {
                self.open_settings(cx);
                self.navigate_settings(subpage, cx);
            }
            PaletteAction::RunWorkflow(flow_id) => {
                self.switch_page(Page::Workbench, cx);
                self.workbench_prepare_run(&flow_id, window, cx);
            }
            PaletteAction::OpenTrack(path) => {
                self.switch_page(Page::Library, cx);
                self.selected_paths.clear();
                self.selected_paths.insert(path.clone());
                if let Some(track) = self.library_track(&path).cloned() {
                    self.select_library_track(track, window, cx);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn render_command_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.overlays.is_open(Overlay::CommandPalette) {
            return div().into_any_element();
        }
        let query = self.command_palette_input.read(cx).value().to_string();
        let items = self.command_palette_items(&query);
        let first_action = items.first().map(|item| item.action.clone());

        ui::modal_scrim("command-palette-backdrop")
            .items_start()
            .pt(px(72.))
            .px_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_overlay(Overlay::CommandPalette, cx);
                }),
            )
            .child(
                ui::dialog_panel()
                    .id("command-palette-card")
                    .w(px(560.))
                    .max_w_full()
                    .max_h(px(460.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter"
                            && let Some(action) = first_action.clone()
                        {
                            this.execute_palette_action(action, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex_none()
                            .min_w_0()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(ui::tokens::border_soft())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .children(ui::layout_probe("palette-query"))
                                    .child(
                                        ui::form_input(&self.command_palette_input)
                                            .prefix(ui::icon(
                                                "search",
                                                16.,
                                                ui::tokens::text_secondary(),
                                            ))
                                            .w_full(),
                                    ),
                            )
                            .child(
                                ui::icon_button("palette-close", "x", "关闭 (Esc)")
                                    .size(px(ui::metrics::CONTROL_H))
                                    .children(ui::layout_probe("palette-close"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_overlay(Overlay::CommandPalette, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("command-palette-list")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .w_full()
                            .max_h(px(390.))
                            .overflow_y_scrollbar()
                            .p_2()
                            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when(items.is_empty(), |list| {
                                list.child(
                                    div()
                                        .py_6()
                                        .flex()
                                        .justify_center()
                                        .text_size(px(12.))
                                        .text_color(ui::tokens::text_tertiary())
                                        .child("没有匹配的页面、流程或曲目"),
                                )
                            })
                            .children(items.into_iter().enumerate().map(|(idx, item)| {
                                let action = item.action.clone();
                                div()
                                    .id(("palette-item", idx))
                                    .w_full()
                                    .flex_none()
                                    .min_w_0()
                                    .px_2()
                                    .py(px(7.))
                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
                                    .cursor_pointer()
                                    .when(idx == 0, |d| d.bg(ui::template_tokens::accent_soft()))
                                    .hover(|d| d.bg(ui::tokens::subtle()))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.execute_palette_action(action.clone(), window, cx);
                                    }))
                                    .child(ui::icon(item.icon, 14., ui::tokens::text_secondary()))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .text_color(ui::tokens::text())
                                                    .child(item.title),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(ui::tokens::text_tertiary())
                                                    .child(item.subtitle),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .px_2()
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(ui::tokens::inset())
                                            .text_size(px(10.))
                                            .text_color(ui::tokens::text_tertiary())
                                            .child(item.badge),
                                    )
                            })),
                    ),
            )
            .into_any_element()
    }
}
