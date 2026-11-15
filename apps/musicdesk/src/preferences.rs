//! Settings navigation and controls follow quiet-md's MIT-licensed settings UI.

use crate::{MusicDesk, Page, library, settings, theme_color, theme_rgba, ui};
use gpui::{prelude::*, *};
use gpui_component::{input::TextInput, scroll::ScrollbarShow};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    General,
    Appearance,
    Sources,
    Downloads,
    Tags,
    About,
    LyricSources,
    TagSources,
    CoverSources,
    DownloadSources,
    Plugins,
    PluginDetails,
    PluginGroup,
}

impl SettingsPage {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::Sources,
        Self::Downloads,
        Self::Tags,
        Self::Plugins,
        Self::About,
    ];

    pub fn parent(self) -> Self {
        match self {
            Self::LyricSources | Self::TagSources | Self::CoverSources => Self::Tags,
            Self::DownloadSources => Self::Sources,
            Self::PluginDetails | Self::PluginGroup => Self::Plugins,
            other => other,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::General => "通用",
            Self::Appearance => "外观",
            Self::Sources => "音乐来源",
            Self::Downloads => "下载",
            Self::Tags => "标签与歌词",
            Self::About => "关于",
            Self::LyricSources => "歌词来源",
            Self::TagSources => "标签来源",
            Self::CoverSources => "封面来源",
            Self::DownloadSources => "下载搜索来源",
            Self::Plugins => "插件",
            Self::PluginDetails => "插件设置",
            Self::PluginGroup => "导入包设置",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::General => "sliders-horizontal",
            Self::Appearance => "palette",
            Self::Sources => "plug",
            Self::Downloads => "download",
            Self::Tags => "tags",
            Self::About => "info",
            Self::LyricSources | Self::TagSources | Self::CoverSources | Self::DownloadSources => {
                "plug"
            }
            Self::Plugins | Self::PluginDetails | Self::PluginGroup => "blocks",
        }
    }
}

/// Groups library folders by their parent directory, keeping the configured order.
pub(crate) fn group_library_folders(
    folders: &[crate::settings::LibraryFolder],
) -> Vec<(std::path::PathBuf, Vec<usize>)> {
    let mut groups: Vec<(std::path::PathBuf, Vec<usize>)> = Vec::new();
    for (index, folder) in folders.iter().enumerate() {
        let parent = folder
            .path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        match groups.iter_mut().find(|(path, _)| *path == parent) {
            Some((_, indices)) => indices.push(index),
            None => groups.push((parent, vec![index])),
        }
    }
    groups
}
impl MusicDesk {
    pub(crate) fn navigate_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        if self.settings_page != page {
            self.settings_status.clear();
            self.settings_page = page;
            cx.notify();
        }
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Settings {
            self.page_before_settings = self.page;
        }
        self.page = Page::Settings;
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.page = self.page_before_settings;
        cx.notify();
    }

    pub fn persist_preferences(&mut self, cx: &mut Context<Self>) {
        self.download_manager.configure(
            self.settings.download_concurrency,
            self.settings.download_connections,
        );
        self.settings_status = match settings::save_settings(&self.settings) {
            Ok(()) => "设置已保存".into(),
            Err(error) => format!("保存设置失败：{error}"),
        };
        cx.notify();
    }

    pub fn toggle_source(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settings.download_sources.toggle(index);
        if let Err(error) = settings::save_settings(&self.settings) {
            self.settings_status = format!("保存来源设置失败：{error}");
        }
        cx.notify();
    }

    pub fn sync_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = self.settings.appearance.is_dark(matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        crate::DARK_MODE.store(self.dark_mode, std::sync::atomic::Ordering::Relaxed);
        gpui_component::Theme::change(
            if self.dark_mode {
                gpui_component::ThemeMode::Dark
            } else {
                gpui_component::ThemeMode::Light
            },
            Some(window),
            cx,
        );
        gpui_component::Theme::global_mut(cx).scrollbar_show = ScrollbarShow::Always;
        // Root otherwise paints an opaque surface underneath the sidebar.
        gpui_component::Theme::global_mut(cx).colors.background = transparent_black();
        window.set_background_appearance(if self.settings.glass_sidebar {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        cx.notify();
    }

    fn segmented(
        &self,
        id: &'static str,
        labels: &[&'static str],
        selected: usize,
        on: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex_none()
            .h(px(28.))
            .p(px(2.))
            .flex()
            .gap(px(2.))
            .rounded(px(9.))
            .bg(theme_rgba(0x0000000b, 0x00000030))
            .children(labels.iter().enumerate().map(|(index, label)| {
                let on = on.clone();
                div()
                    .id((id, index))
                    .h_full()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .when(index == selected, |d| {
                        d.bg(theme_color(0xffffff, 0x636366))
                            .shadow_sm()
                            .text_color(theme_color(0x25272b, 0xffffff))
                    })
                    .when(index != selected, |d| {
                        d.text_color(theme_color(0x85878c, 0x9c9fa0))
                            .hover(|style| style.text_color(theme_color(0x25272b, 0xffffff)))
                    })
                    .child(*label)
                    .on_click(cx.listener(move |this, _, window, cx| on(this, index, window, cx)))
            }))
    }

    pub fn render_preferences(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .scrollers
            .settings_page
            .replace(Some(self.settings_page))
            != Some(self.settings_page)
        {
            self.scrollers.settings_form.reset_scroll();
        }
        let page = self.settings_page;
        let body = match page {
            SettingsPage::General => self.general_preferences(cx),
            SettingsPage::Appearance => self.appearance_preferences(cx),
            SettingsPage::Sources => self.source_preferences(cx),
            SettingsPage::Downloads => self.download_preferences(cx),
            SettingsPage::Tags => self.tag_preferences(cx),
            SettingsPage::About => self.about_preferences(cx),
            SettingsPage::LyricSources => self.lyric_source_preferences(cx),
            SettingsPage::TagSources => self.tag_source_preferences(cx),
            SettingsPage::CoverSources => self.render_unified_sources("searchCovers", cx),
            SettingsPage::DownloadSources => self.download_source_preferences(cx),
            SettingsPage::Plugins => self.render_plugin_preferences(cx),
            SettingsPage::PluginDetails => self.render_plugin_details(cx),
            SettingsPage::PluginGroup => self.render_plugin_group(cx),
        };
        div()
            .id("settings-content")
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_none()
                    .px(px(32.))
                    .pt(px(20.))
                    .pb(px(64.))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(640.))
                            .flex()
                            .flex_col()
                            .gap(px(28.))
                            .when(!self.settings.sidebar_open, |d| {
                                d.child(div().flex().flex_wrap().gap(px(4.)).children(
                                    SettingsPage::ALL.into_iter().map(|tab| {
                                        ui::button(
                                            match tab {
                                                SettingsPage::General => "tab-general",
                                                SettingsPage::Appearance => "tab-appearance",
                                                SettingsPage::Sources => "tab-sources",
                                                SettingsPage::Downloads => "tab-downloads",
                                                SettingsPage::Tags => "tab-tags",
                                                SettingsPage::About => "tab-about",
                                                _ => "tab-nested",
                                            },
                                            tab.title(),
                                        )
                                        .when(tab == page.parent(), |d| {
                                            d.bg(theme_color(0xeaf1fd, 0x35445d))
                                        })
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.navigate_settings(tab, cx);
                                            }),
                                        )
                                    }),
                                ))
                            })
                            .when(page.parent() != page, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            ui::icon_button(
                                                "settings-subpage-back",
                                                "arrow-left",
                                                "返回上一级",
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.navigate_settings(page.parent(), cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(theme_color(0x85878c, 0x929599))
                                                .child(page.parent().title()),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .px(px(4.))
                                    .text_size(px(20.))
                                    .line_height(px(27.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(page.title()),
                            )
                            .child(body)
                            .when(!self.settings_status.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(px(4.))
                                        .text_size(px(12.))
                                        .text_color(theme_color(0x85878c, 0x929599))
                                        .child(self.settings_status.clone()),
                                )
                            }),
                    ),
            )
            .map(|d| {
                self.scrollers
                    .settings_form
                    .render("settings-form-scroll", d)
            })
    }

    fn concurrency_control(
        &self,
        id: &'static str,
        current: usize,
        matching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let values = [1, 2, 3, 4, 6, 8];
        self.segmented(
            id,
            &["1", "2", "3", "4", "6", "8"],
            values.iter().position(|&n| n == current).unwrap_or(0),
            move |this, index, _, cx| {
                if matching {
                    this.settings.match_concurrency = values[index];
                } else {
                    this.settings.download_concurrency = values[index];
                }
                this.persist_preferences(cx);
            },
            cx,
        )
    }

    fn general_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "双击歌曲",
                        None,
                        self.segmented(
                            "library-double-click",
                            &["匹配标签", "编辑标签"],
                            usize::from(!self.settings.library_double_click_matches),
                            |this, i, _, cx| {
                                this.settings.library_double_click_matches = i == 0;
                                this.persist_preferences(cx);
                            },
                            cx,
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "关闭窗口后驻留后台",
                        Some("Windows 通知区域可重新打开或退出；后台继续下载与监听曲库".into()),
                        ui::switch("close-to-tray", self.settings.close_to_tray).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.close_to_tray = !this.settings.close_to_tray;
                                this.persist_preferences(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "界面语言",
                        None,
                        div()
                            .text_size(px(13.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("简体中文"),
                    )
                    .into_any_element(),
                    ui::navigation_row(
                        "general-download-settings",
                        "下载位置",
                        Some(self.settings.download_directory.display().to_string()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::Downloads, cx);
                    }))
                    .into_any_element(),
                    ui::navigation_row(
                        "general-source-settings",
                        "音乐来源",
                        Some("管理搜索与下载来源".into()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::Sources, cx);
                    }))
                    .into_any_element(),
                ],
            ))
    }

    fn appearance_preferences(&self, cx: &mut Context<Self>) -> Div {
        let selected = match self.settings.appearance {
            settings::Appearance::System => 0,
            settings::Appearance::Light => 1,
            settings::Appearance::Dark => 2,
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "外观",
                        Some("跟随系统时，自动响应 Windows 深浅色切换".into()),
                        self.segmented(
                            "appearance",
                            &["跟随系统", "浅色", "深色"],
                            selected,
                            |this, index, window, cx| {
                                this.settings.appearance = [
                                    settings::Appearance::System,
                                    settings::Appearance::Light,
                                    settings::Appearance::Dark,
                                ][index];
                                this.sync_appearance(window, cx);
                                this.persist_preferences(cx);
                            },
                            cx,
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "玻璃侧栏",
                        Some("透过系统模糊材质呈现桌面背景色彩".into()),
                        ui::switch("pref-glass", self.settings.glass_sidebar).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.settings.glass_sidebar = !this.settings.glass_sidebar;
                                this.sync_appearance(window, cx);
                                this.persist_preferences(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                ],
            ))
            .child(self.appearance_preview())
    }

    fn appearance_preview(&self) -> Div {
        // A compact live sample uses the active palette and the real sidebar rhythm.
        div()
            .w_full()
            .h(px(210.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme_rgba(0x00000010, 0xffffff14))
            .overflow_hidden()
            .flex()
            .child(
                div()
                    .w(px(148.))
                    .h_full()
                    .bg(theme_color(0xe9ebef, 0x292c34))
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(ui::icon(
                        "panel-left-close",
                        17.,
                        theme_color(0x66696e, 0xb8babc),
                    ))
                    .child(
                        div()
                            .h(px(26.))
                            .rounded(px(7.))
                            .bg(theme_rgba(0x0000000e, 0xffffff14))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(7.))
                            .child(ui::icon("search", 14., theme_color(0x66696e, 0xb8babc)))
                            .child(div().text_size(px(11.)).child("音乐搜索")),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w(px(90.))
                            .rounded_full()
                            .bg(theme_rgba(0x00000012, 0xffffff18)),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w(px(70.))
                            .rounded_full()
                            .bg(theme_rgba(0x00000012, 0xffffff18)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .bg(theme_color(0xffffff, 0x1c1c1e))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("让音乐，回到你的收藏。"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("简洁的界面，专注搜索、下载与整理。"),
                    )
                    .child(
                        div()
                            .h(px(30.))
                            .w_full()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(theme_rgba(0x00000010, 0xffffff14)),
                    )
                    .child(div().flex().gap(px(6.)).children(
                        ["网易云", "QQ 音乐", "酷狗"].into_iter().map(|label| {
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .text_size(px(10.))
                                .bg(theme_color(0xf3f4f5, 0x2b2c30))
                                .child(label)
                        }),
                    )),
            )
    }

    fn source_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                Some("ChKSz"),
                vec![
                    ui::row(
                        "API Key",
                        Some("密钥保存在系统凭据管理器中".into()),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(180.))
                                    .child(TextInput::new(&self.key_input).h(px(30.))),
                            )
                            .child(
                                ui::icon_button("save-api-key", "check", "保存 API Key").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        let key = this.key_input.read(cx).value().to_string();
                                        if key.trim().is_empty() {
                                            this.settings_status = "请输入有效的 API Key".into();
                                        } else {
                                            match settings::save_api_key(key.trim()) {
                                                Ok(()) => {
                                                    this.api_key = Some(key.trim().into());
                                                    this.key_input.update(cx, |state, cx| {
                                                        state.set_value("", window, cx)
                                                    });
                                                    this.settings_status =
                                                        "API Key 已安全保存".into();
                                                }
                                                Err(error) => {
                                                    this.settings_status =
                                                        format!("保存 API Key 失败：{error}")
                                                }
                                            }
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .into_any_element(),
                    ui::row(
                        "密钥状态",
                        Some("支持网易云音乐、QQ 音乐和酷狗音乐".into()),
                        div()
                            .text_size(px(12.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child(if self.api_key.is_some() {
                                "密钥已保存"
                            } else {
                                "待配置"
                            }),
                    )
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                Some("搜索结果排序"),
                vec![
                    ui::row(
                        "排序方式",
                        Some("按来源顺序、相关程度或名称排列".into()),
                        self.segmented(
                            "search-sort",
                            &["音源优先", "匹配度", "歌名", "歌手"],
                            match self.settings.search_sort {
                                settings::SearchSort::Source => 0,
                                settings::SearchSort::Relevance => 1,
                                settings::SearchSort::Title => 2,
                                settings::SearchSort::Artist => 3,
                            },
                            |this, index, _, cx| {
                                this.settings.search_sort = [
                                    settings::SearchSort::Source,
                                    settings::SearchSort::Relevance,
                                    settings::SearchSort::Title,
                                    settings::SearchSort::Artist,
                                ][index];
                                this.persist_preferences(cx);
                            },
                            cx,
                        ),
                    )
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                Some("来源"),
                vec![
                    ui::row(
                        "下载搜索来源",
                        Some("启用来源并调整搜索顺序".into()),
                        ui::icon("chevron-right", 17., theme_color(0x85878c, 0x929599)),
                    )
                    .id("navigate-download-sources")
                    .cursor_pointer()
                    .hover(|d| d.bg(theme_rgba(0x00000008, 0xffffff08)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::DownloadSources, cx);
                    }))
                    .into_any_element(),
                ],
            ))
    }

    fn download_source_preferences(&self, cx: &mut Context<Self>) -> Div {
        self.render_unified_sources("musicUrl", cx)
    }

    fn download_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                None,
                vec![
                    ui::navigation_row(
                        "choose-download-directory",
                        "下载文件夹",
                        Some(self.settings.download_directory.display().to_string()),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_directory(false, window, cx);
                    }))
                    .into_any_element(),
                    ui::row(
                        "同时下载歌曲数",
                        Some("限制完整下载任务的并发数，含解析和标签补全".into()),
                        self.concurrency_control(
                            "download-parallel",
                            self.settings.download_concurrency,
                            false,
                            cx,
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "每首歌曲连接数",
                        Some("支持 Range 且大于 8 MB 时启用分段；不支持则自动回退".into()),
                        self.segmented(
                            "download-connections",
                            &["1", "2", "4"],
                            match self.settings.download_connections {
                                2 => 1,
                                4 => 2,
                                _ => 0,
                            },
                            |this, index, _, cx| {
                                this.settings.download_connections = [1, 2, 4][index];
                                this.persist_preferences(cx);
                            },
                            cx,
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "文件命名",
                        Some("自动处理 Windows 文件名中的无效字符".into()),
                        div()
                            .text_size(px(12.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("{title}-{artist}.{format}"),
                    )
                    .into_any_element(),
                    ui::row(
                        "自动匹配标签",
                        Some("下载后直接写入歌曲、歌手、专辑和匹配的歌词".into()),
                        ui::switch("toggle-auto-tags", self.settings.auto_tag_downloads).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.auto_tag_downloads =
                                    !this.settings.auto_tag_downloads;
                                this.persist_preferences(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                Some("标签与歌词"),
                vec![
                    ui::navigation_row(
                        "download-tag-settings",
                        "保存方式",
                        Some("分别设置内嵌歌词和同目录 LRC 文件".into()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::Tags, cx);
                    }))
                    .into_any_element(),
                ],
            ))
    }

    fn lyric_search_preferences(&self, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<AnyElement> = vec![
            ui::row(
                "优先歌词格式",
                Some("优先格式不可用时自动回退".into()),
                self.segmented(
                    "lyric-format",
                    &["逐字", "逐行"],
                    usize::from(!self.settings.lyric_prefer_word),
                    |this, i, _, cx| {
                        this.settings.lyric_prefer_word = i == 0;
                        this.persist_preferences(cx);
                    },
                    cx,
                ),
            )
            .into_any_element(),
        ];
        for (id, title, on) in [
            (0usize, "加入翻译", self.settings.lyric_translation),
            (1, "加入罗马音", self.settings.lyric_romanization),
        ] {
            rows.push(
                ui::row(
                    title,
                    None,
                    ui::switch(("lyric-aux", id), on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if id == 0 {
                                this.settings.lyric_translation = !this.settings.lyric_translation;
                            } else {
                                this.settings.lyric_romanization =
                                    !this.settings.lyric_romanization;
                            }
                            this.persist_preferences(cx);
                        },
                    )),
                )
                .into_any_element(),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(Some("歌词偏好"), rows))
            .child(ui::group(
                Some("来源"),
                vec![
                    ui::row(
                        "标签来源",
                        Some("启用来源，调整同等匹配度候选的优先顺序".into()),
                        ui::icon("chevron-right", 17., theme_color(0x85878c, 0x929599)),
                    )
                    .id("navigate-tag-sources")
                    .cursor_pointer()
                    .hover(|d| d.bg(theme_rgba(0x00000008, 0xffffff08)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::TagSources, cx);
                    }))
                    .into_any_element(),
                    ui::navigation_row(
                        "navigate-cover-sources",
                        "封面来源",
                        Some("启用来源与优先级".into()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::CoverSources, cx);
                    }))
                    .into_any_element(),
                    ui::row(
                        "歌词来源",
                        Some(format!(
                            "已启用 {} 个来源 · 管理来源与搜索顺序",
                            self.settings.lyric_sources.enabled_count()
                        )),
                        ui::icon("chevron-right", 17., theme_color(0x85878c, 0x929599)),
                    )
                    .id("navigate-lyric-sources")
                    .cursor_pointer()
                    .hover(|d| d.bg(theme_rgba(0x00000008, 0xffffff08)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::LyricSources, cx);
                    }))
                    .into_any_element(),
                ],
            ))
    }
    fn tag_source_preferences(&self, cx: &mut Context<Self>) -> Div {
        self.render_unified_sources("searchSongs", cx)
    }

    fn lyric_source_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme_color(0x85878c, 0x929599))
                    .child("按此顺序择优；歌词格式按上一级偏好选择。"),
            )
            .child(self.render_unified_sources("getLyrics", cx))
            .child(ui::group(
                Some("服务凭据"),
                vec![
                    ui::row(
                        "LrcShare 凭据",
                        Some(
                            "保存在系统凭据库；留空保存可移除。插件的发布凭据不在公开源码中。"
                                .into(),
                        ),
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(170.))
                                    .child(TextInput::new(&self.lrcshare_input)),
                            )
                            .child(
                                ui::icon_button(
                                    "save-lrcshare-key",
                                    "key-round",
                                    "保存或移除 LrcShare API Key",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let key = this.lrcshare_input.read(cx).value().to_string();
                                        match settings::save_lrcshare_key(&key) {
                                            Ok(()) => {
                                                this.lrcshare_input.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                this.settings_status = "LrcShare 凭据已更新".into();
                                            }
                                            Err(e) => {
                                                this.settings_status = format!("凭据保存失败：{e}")
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
                ],
            ))
    }
    fn tag_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(Some("匹配与覆盖"), {
                let mut rows: Vec<AnyElement> = vec![div().relative().children(ui::layout_probe("match-field-grid")).p_4().flex().flex_wrap().gap_x_4().gap_y_1()
                    .children((0..library::MetadataField::COUNT).map(|index|
                        ui::checkbox(("match-field-setting",index),library::MetadataField::LABELS[index],self.settings.match_fields[index]).w(px(116.)).on_click(cx.listener(move |this,_,_,cx| {
                            this.settings.match_fields[index]= !this.settings.match_fields[index];this.persist_preferences(cx);
                        })))).into_any_element()];
                rows.push(ui::row("覆盖已有标签",Some("关闭时只补全空白字段。用于自动匹配与按设置匹配；单独匹配歌词、封面会替换该字段。".into()),
                    ui::switch("overwrite-existing-tags",self.settings.overwrite_existing_tags).on_click(cx.listener(|this,_,_,cx|{
                        this.settings.overwrite_existing_tags= !this.settings.overwrite_existing_tags;this.persist_preferences(cx);
                    }))).into_any_element());
                rows
            }))
            .child(self.lyric_search_preferences(cx))
            .child(ui::group(
                Some("歌词保存"),
                vec![
                    ui::row(
                        "同时匹配歌曲数",
                        Some("用于批量匹配和后台匹配；修改后下一批任务生效".into()),
                        self.concurrency_control(
                            "match-parallel",
                            self.settings.match_concurrency,
                            true,
                            cx,
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "内嵌歌词",
                        Some("将匹配的歌词写入音频文件标签".into()),
                        ui::switch("toggle-embedded-lyrics", self.settings.embed_lyrics).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.embed_lyrics = !this.settings.embed_lyrics;
                                this.persist_preferences(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "同时保存 LRC",
                        Some("在歌曲旁保存同名歌词文件".into()),
                        ui::switch("toggle-sidecar-lyrics", self.settings.save_sidecar_lrc)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.save_sidecar_lrc = !this.settings.save_sidecar_lrc;
                                this.persist_preferences(cx);
                            })),
                    )
                    .into_any_element(),

                ],
            ))
            .child(ui::group(
                Some("本地曲库"),
                vec![
                    ui::row(
                        "按字段编辑",
                        Some("选择单首歌曲，匹配候选或手动修改内容".into()),
                        ui::icon_button("settings-open-library", "library", "打开曲库").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.page = Page::Library;
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
                ],
            ))
            .when(!self.settings.auto_tag_downloads, |d| {
                d.child(
                    div()
                        .px(px(4.))
                        .text_size(px(12.))
                        .text_color(theme_color(0x85878c, 0x929599))
                        .child("下载自动写入尚未开启，可在「下载」中开启自动匹配标签。"),
                )
            })
    }

    pub(crate) fn library_folder_preferences(&self, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.settings.library_folders.is_empty() {
            rows.push(
                div()
                    .w_full()
                    .py(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .child(ui::empty_state(
                        "folder-open",
                        "还没有音乐文件夹",
                        "添加一个文件夹后，曲库会自动扫描并纳入管理",
                    ))
                    .into_any_element(),
            );
        } else {
            for (position, (parent, indices)) in
                group_library_folders(&self.settings.library_folders)
                    .into_iter()
                    .enumerate()
            {
                let collapsed = self.library_folder_groups_collapsed.contains(&parent);
                let toggle = parent.clone();
                let label = parent.display().to_string();
                rows.push(
                    div()
                        .id(("library-folder-group", position))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(10.))
                        .bg(ui::tokens::subtle())
                        .border_b_1()
                        .border_color(ui::tokens::border_soft())
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if !this.library_folder_groups_collapsed.remove(&toggle) {
                                    this.library_folder_groups_collapsed.insert(toggle.clone());
                                }
                                cx.notify();
                            }),
                        )
                        .child(ui::icon(
                            if collapsed {
                                "chevron-right"
                            } else {
                                "arrow-down"
                            },
                            14.,
                            ui::tokens::text_tertiary(),
                        ))
                        .child(ui::icon("folder", 15., ui::tokens::text_secondary()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(ui::tokens::text_tertiary())
                                .child(format!("{} 个文件夹", indices.len())),
                        )
                        .into_any_element(),
                );
                if collapsed {
                    continue;
                }
                for index in indices {
                    let folder = &self.settings.library_folders[index];
                    let folder_name = folder
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "音乐文件夹".into());
                    let path = folder.path.clone();
                    let scan_path = path.clone();
                    let match_path = path.clone();
                    let remove_path = path.clone();
                    rows.push(
                        ui::row(
                            folder_name,
                            Some(folder.path.display().to_string()),
                            ui::icon_button(
                                ("remove-library-folder", index),
                                "trash-2",
                                "移除此文件夹",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings
                                        .library_folders
                                        .retain(|item| item.path != remove_path);
                                    this.settings.library_directory = this
                                        .settings
                                        .library_folders
                                        .first()
                                        .map(|item| item.path.clone());
                                    this.watch_attempts.clear();
                                    this.persist_preferences(cx);
                                    this.scan_library(cx);
                                },
                            )),
                        )
                        .into_any_element(),
                    );
                    rows.push(
                        ui::row(
                            "自动扫描",
                            None,
                            ui::switch(("folder-auto-scan", index), folder.auto_scan).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(item) = this
                                        .settings
                                        .library_folders
                                        .iter_mut()
                                        .find(|item| item.path == scan_path)
                                    {
                                        item.auto_scan = !item.auto_scan;
                                    }
                                    this.persist_preferences(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                    );
                    rows.push(
                        ui::row(
                            "自动匹配标签",
                            None,
                            ui::switch(("folder-auto-match", index), folder.auto_match).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(item) = this
                                        .settings
                                        .library_folders
                                        .iter_mut()
                                        .find(|item| item.path == match_path)
                                    {
                                        item.auto_match = !item.auto_match;
                                        this.settings.auto_tag_new_files = item.auto_match;
                                    }
                                    this.watch_attempts.clear();
                                    this.persist_preferences(cx);
                                    this.scan_library(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                    );
                }
            }
        }
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(ui::group(Some("目录"), rows));
        body.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    ui::button("add-library-folder", "添加音乐文件夹")
                        .child(ui::icon("plus", 15., ui::tokens::text_secondary()))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.import_library(window, cx)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(ui::tokens::text_tertiary())
                        .child("导入文件夹后立即扫描，不监视后续变化"),
                ),
        )
    }

    fn about_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(
                div()
                    .pt(px(24.))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(64.))
                            .rounded(px(18.))
                            .bg(theme_color(0xeaf1fd, 0x283244))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon("music-2", 32., theme_color(0x3a85f7, 0x80aef9))),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("MusicDesk"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child(format!("版本 {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("搜索、下载与整理你的音乐收藏。"),
                    ),
            )
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "开源许可",
                        Some("界面组件改编自 quiet.md；图标来自 Lucide".into()),
                        ui::button(
                            "show-open-source-licenses",
                            if self.show_licenses {
                                "收起"
                            } else {
                                "查看许可"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_licenses = !this.show_licenses;
                            cx.notify();
                        })),
                    )
                    .into_any_element(),
                ],
            ))
            .when(self.show_licenses, |d| {
                d.child(
                    div()
                        .p(px(16.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(theme_color(0x85878c, 0x929599))
                        .child(concat!(
                            "quiet.md\n\n",
                            include_str!("../../../licenses/quiet-md-MIT.txt"),
                            "\n\nLucide\n\n",
                            include_str!("../../../licenses/lucide-ISC.txt"),
                            "\n\nSPW Lyrics (protocol and QRC codec reference)\n\n",
                            include_str!("../../../licenses/SPW-Lyrics-MIT.txt"),
                            "\n\nQuickJS\n\n",
                            include_str!("../../../licenses/QuickJS-LICENSE.txt"),
                            "\n\nrquickjs\n\n",
                            include_str!("../../../licenses/rquickjs-MIT.txt"),
                            "\n\nhyphen English patterns\n\n",
                            include_str!("../../../licenses/hyphen-ISC.txt"),
                            "\n\nFerrous-opencc / OpenCC\n\n",
                            include_str!("../../../licenses/Ferrous-OpenCC-NOTICE.txt"),
                            "\n\n",
                            include_str!("../../../licenses/Apache-2.0.txt")
                        )),
                )
            })
    }
}

#[cfg(test)]
mod folder_group_tests {
    use super::group_library_folders;
    use crate::settings::LibraryFolder;
    use std::path::PathBuf;

    fn folder(path: &str) -> LibraryFolder {
        LibraryFolder {
            path: PathBuf::from(path),
            auto_scan: true,
            auto_match: false,
        }
    }

    #[test]
    fn folders_group_by_parent_in_configured_order() {
        let folders = [
            folder(r"D:\Music\A\one"),
            folder(r"D:\Music\B\two"),
            folder(r"D:\Music\A\three"),
        ];
        let groups = group_library_folders(&folders);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, PathBuf::from(r"D:\Music\A"));
        assert_eq!(groups[0].1, vec![0, 2]);
        assert_eq!(groups[1].0, PathBuf::from(r"D:\Music\B"));
        assert_eq!(groups[1].1, vec![1]);
    }

    #[test]
    fn a_folder_without_a_parent_still_forms_a_group() {
        let groups = group_library_folders(&[folder("music")]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, PathBuf::new());
        assert_eq!(groups[0].1, vec![0]);
    }
}
