//! Settings navigation and controls follow quiet-md's MIT-licensed settings UI.

use crate::{MusicDesk, Page, settings, theme_color, theme_rgba, ui};
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    General,
    Appearance,
    Sources,
    Downloads,
    Tags,
    About,
}

impl SettingsPage {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Appearance,
        Self::Sources,
        Self::Downloads,
        Self::Tags,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "通用",
            Self::Appearance => "外观",
            Self::Sources => "音乐来源",
            Self::Downloads => "下载",
            Self::Tags => "标签与歌词",
            Self::About => "关于",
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
        }
    }
}

impl MusicDesk {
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
        self.status = match settings::save_settings(&self.settings) {
            Ok(()) => "设置已保存".into(),
            Err(error) => format!("保存设置失败：{error}"),
        };
        cx.notify();
    }

    pub fn toggle_source(&mut self, index: usize, cx: &mut Context<Self>) {
        self.enabled_sources[index] = !self.enabled_sources[index];
        self.settings.enabled_sources = self.enabled_sources;
        if let Err(error) = settings::save_settings(&self.settings) {
            self.status = format!("保存来源设置失败：{error}");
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

    pub fn render_preferences(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let page = self.settings_page;
        let body = match page {
            SettingsPage::General => self.general_preferences(cx),
            SettingsPage::Appearance => self.appearance_preferences(cx),
            SettingsPage::Sources => self.source_preferences(cx),
            SettingsPage::Downloads => self.download_preferences(cx),
            SettingsPage::Tags => self.tag_preferences(cx),
            SettingsPage::About => self.about_preferences(cx),
        };
        div()
            .id("settings-content")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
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
                                            },
                                            tab.title(),
                                        )
                                        .when(tab == page, |d| {
                                            d.bg(theme_color(0xeaf1fd, 0x35445d))
                                        })
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.settings_page = tab;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ))
                            })
                            .child(
                                div()
                                    .px(px(4.))
                                    .text_size(px(22.))
                                    .line_height(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(page.title()),
                            )
                            .child(body)
                            .when(!self.status.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(px(4.))
                                        .text_size(px(12.))
                                        .text_color(theme_color(0x85878c, 0x929599))
                                        .child(self.status.clone()),
                                )
                            }),
                    ),
            )
    }

    fn general_preferences(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().gap(px(28.)).child(ui::group(
            None,
            vec![
                ui::row(
                    "界面语言",
                    None,
                    div()
                        .text_size(px(13.))
                        .text_color(theme_color(0x85878c, 0x929599))
                        .child("简体中文"),
                )
                .into_any_element(),
                ui::row(
                    "下载位置",
                    Some(self.settings.download_directory.display().to_string()),
                    ui::button("general-download-settings", "管理下载").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.settings_page = SettingsPage::Downloads;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
                ui::row(
                    "音乐来源",
                    Some(
                        if self.api_key.is_some() {
                            "ChKSz 已配置"
                        } else {
                            "添加 API Key 后即可搜索和下载"
                        }
                        .into(),
                    ),
                    ui::button("general-source-settings", "管理来源").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.settings_page = SettingsPage::Sources;
                            cx.notify();
                        },
                    )),
                )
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
                            .child(ui::button("save-api-key", "保存").on_click(cx.listener(
                                |this, _, window, cx| {
                                    let key = this.key_input.read(cx).value().to_string();
                                    if key.trim().is_empty() {
                                        this.status = "请输入有效的 API Key".into();
                                    } else {
                                        match settings::save_api_key(key.trim()) {
                                            Ok(()) => {
                                                this.api_key = Some(key.trim().into());
                                                this.key_input.update(cx, |state, cx| {
                                                    state.set_value("", window, cx)
                                                });
                                                this.status = "API Key 已安全保存".into();
                                            }
                                            Err(error) => {
                                                this.status = format!("保存 API Key 失败：{error}")
                                            }
                                        }
                                    }
                                    cx.notify();
                                },
                            ))),
                    )
                    .into_any_element(),
                    ui::row(
                        "连接状态",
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
                Some("聚合搜索"),
                ["网易云音乐", "QQ 音乐", "酷狗音乐"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        ui::row(
                            label,
                            Some("在搜索结果中显示此来源".into()),
                            ui::switch(
                                ["pref-source-netease", "pref-source-qq", "pref-source-kugou"]
                                    [index],
                                self.enabled_sources[index],
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.toggle_source(index, cx);
                                },
                            )),
                        )
                        .into_any_element()
                    })
                    .collect(),
            ))
    }

    fn download_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "下载文件夹",
                        Some(self.settings.download_directory.display().to_string()),
                        ui::button("choose-download-directory", "更改…").on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                    this.settings.download_directory = path;
                                    this.persist_preferences(cx);
                                }
                            },
                        )),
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
                    ui::row(
                        "保存方式",
                        Some("分别设置内嵌歌词和同目录 LRC 文件".into()),
                        ui::button("download-tag-settings", "管理歌词").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.settings_page = SettingsPage::Tags;
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
                ],
            ))
    }

    fn tag_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                Some("歌词保存"),
                vec![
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
                    ui::row(
                        "匹配优先级",
                        Some("没有逐字版本时，自动回退到行级歌词".into()),
                        div()
                            .text_size(px(12.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("逐字优先"),
                    )
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                Some("本地曲库"),
                vec![
                    ui::row(
                        "按字段编辑",
                        Some("只写入勾选的歌曲、歌手、专辑或歌词字段".into()),
                        ui::button("settings-open-library", "打开曲库").on_click(cx.listener(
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

    fn about_preferences(&self, cx: &mut Context<Self>) -> Div {
        div()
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
                            include_str!("../../../licenses/lucide-ISC.txt")
                        )),
                )
            })
    }
}
