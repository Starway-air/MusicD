//! Full-height quiet.md-style workspace with one integrated 48px page header.

use crate::{
    MusicDesk, Page,
    preferences::SettingsPage,
    theme_color, theme_rgba,
    ui::{self, TitleBarExt},
};
use gpui::{prelude::*, *};

actions!(musicdesk, [ToggleSidebar, CloseSettings]);

impl Render for MusicDesk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::DARK_MODE.store(self.dark_mode, std::sync::atomic::Ordering::Relaxed);
        let muted = theme_color(0x85878c, 0x929599);
        let ink = theme_color(0x25272b, 0xf1f2f3);
        let accent = theme_color(0x3a85f7, 0x80aef9);
        let main = match self.page {
            Page::Search => self
                .render_search(cx, muted, ink, accent)
                .into_any_element(),
            Page::Queue => self.render_queue(muted, ink).into_any_element(),
            Page::Library => self.render_library(cx, muted, ink).into_any_element(),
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
                theme_rgba(0xf0f1f3c8, 0x202226b8)
            } else {
                theme_rgba(0xedeef0ff, 0x252629ff)
            })
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &CloseSettings, _, cx| {
                if this.page == Page::Settings {
                    this.close_settings(cx);
                }
            }))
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
                    .bg(theme_color(0xffffff, 0x1c1c1e))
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
            // Same top edge as the page and sidebar, without an additional title bar.
            .children(ui::window_controls(window))
    }
}

impl MusicDesk {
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
            .child(
                ui::icon_button("go-home", "home", "返回音乐搜索").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.page = Page::Search;
                        cx.notify();
                    },
                )),
            )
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
            .when(self.page != Page::Settings, |d| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(match self.page {
                            Page::Search => "音乐搜索",
                            Page::Queue => "下载队列",
                            Page::Library => "本地曲库",
                            Page::Settings => "设置",
                        }),
                )
            })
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
            .w(px(ui::SIDEBAR_W))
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
                                self.settings_page == page,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings_page = page;
                                    cx.notify();
                                },
                            ))
                        }))
                    })
                    .when(!settings, |d| {
                        d.child(
                            ui::nav_item("sidebar-home", "home", "MusicDesk", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.page = Page::Search;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            div()
                                .h(px(44.))
                                .pt(px(10.))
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
                            ]
                            .into_iter()
                            .map(|(page, icon, label)| {
                                ui::nav_item(label, icon, label, self.page == page)
                                    .when(page == Page::Queue && !self.downloads.is_empty(), |d| {
                                        d.child(div().flex_1()).child(
                                            div()
                                                .mr(px(6.))
                                                .text_size(px(11.))
                                                .text_color(theme_color(0x85878c, 0x929599))
                                                .child(self.downloads.len().to_string()),
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.page = page;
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
