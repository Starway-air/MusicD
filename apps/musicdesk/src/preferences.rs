//! Settings navigation and controls follow quiet-md's MIT-licensed settings UI.

use crate::{MusicDesk, Page, backdrop, library, settings, theme_color, theme_rgba, ui};
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    General,
    Appearance,
    Sources,
    Downloads,
    AiModels,
    Tags,
    About,
    LyricSources,
    TagSources,
    CoverSources,
    DownloadSources,
    Plugins,
    PluginDetails,
    PluginGroup,
    AudioOutputs,
    ThemeGallery,
}

impl SettingsPage {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Appearance,
        Self::Sources,
        Self::Downloads,
        Self::Tags,
        Self::Plugins,
        Self::AiModels,
        Self::About,
    ];

    pub fn visible_pages() -> Vec<Self> {
        let has_search = crate::plugins::has_music_search_plugin();
        Self::ALL
            .into_iter()
            .filter(|page| has_search || !matches!(page, Self::Sources | Self::Downloads))
            .collect()
    }

    pub fn parent(self) -> Self {
        match self {
            Self::AudioOutputs => Self::General,
            Self::ThemeGallery => Self::Appearance,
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
            Self::AiModels => "AI 模型",
            Self::Tags => "标签与歌词",
            Self::About => "关于",
            Self::LyricSources => "歌词来源",
            Self::TagSources => "标签来源",
            Self::CoverSources => "封面来源",
            Self::DownloadSources => "下载搜索来源",
            Self::Plugins => "扩展包",
            Self::PluginDetails => "插件设置",
            Self::PluginGroup => "扩展包详情",
            Self::AudioOutputs => "音频输出设备",
            Self::ThemeGallery => "12 套主题风格库",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::General => "sliders-horizontal",
            Self::AudioOutputs => "volume-2",
            Self::ThemeGallery => "palette",
            Self::Appearance => "palette",
            Self::Sources => "plug",
            Self::Downloads => "download",
            Self::AiModels => "sparkles",
            Self::Tags => "tags",
            Self::About => "info",
            Self::LyricSources | Self::TagSources | Self::CoverSources | Self::DownloadSources => {
                "plug"
            }
            Self::Plugins | Self::PluginDetails | Self::PluginGroup => "package",
        }
    }
}

impl MusicDesk {
    pub(crate) fn navigate_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        if self.settings_page != page {
            self.settings_status.clear();
            self.source_context_menu = None;
            self.settings_page = page;
            if page == SettingsPage::AudioOutputs && !self.audio_devices_loading {
                self.refresh_audio_output_devices(cx);
            }
            cx.notify();
        }
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Settings {
            self.page_before_settings = self.page;
        }
        if self.audio_output_devices.is_empty() && !self.audio_devices_loading {
            self.refresh_audio_output_devices(cx);
        }
        self.switch_page(Page::Settings, cx);
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.source_context_menu = None;
        self.page = self.page_before_settings;
        cx.notify();
    }

    pub fn persist_preferences(&mut self, cx: &mut Context<Self>) {
        self.audition
            .set_output_device(self.settings.audio_output_device.clone());
        self.download_manager.configure(
            self.settings.download_concurrency,
            self.settings.download_connections,
        );
        self.download_manager.set_naming(
            self.settings.download_filename_template.clone(),
            self.settings.download_folder_mode,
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
        ui::set_animations_enabled(self.settings.animations_enabled);
        self.dark_mode = self.settings.appearance.is_dark(matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        crate::DARK_MODE.store(self.dark_mode, std::sync::atomic::Ordering::Relaxed);
        self.settings.sync_visuals();
        gpui_component::Theme::change(
            if self.dark_mode {
                gpui_component::ThemeMode::Dark
            } else {
                gpui_component::ThemeMode::Light
            },
            Some(window),
            cx,
        );
        gpui_component::Theme::global_mut(cx).scrollbar_mode =
            gpui_component::scroll::ScrollbarMode::Hover;
        // Root otherwise paints an opaque surface underneath the sidebar.
        gpui_component::Theme::global_mut(cx).colors.background = transparent_black();
        window.set_background_appearance(if self.settings.effective_backdrop().is_translucent() {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(handle)) =
                HasWindowHandle::window_handle(window).map(|value| value.as_raw())
            {
                backdrop::apply_window_backdrop(
                    handle.hwnd.get(),
                    self.settings.effective_backdrop(),
                    self.dark_mode,
                );
            }
        }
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
        ui::control_track().children(labels.iter().enumerate().map(|(index, label)| {
            let on = on.clone();
            ui::track_segment((id, index), *label, index == selected)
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
            SettingsPage::ThemeGallery => self.theme_gallery_preferences(cx),
            SettingsPage::Sources => self.source_preferences(cx),
            SettingsPage::Downloads => self.download_preferences(cx),
            SettingsPage::AiModels => self.ai_model_preferences(cx),
            SettingsPage::Tags => self.tag_preferences(cx),
            SettingsPage::About => self.about_preferences(cx),
            SettingsPage::LyricSources => self.lyric_source_preferences(cx),
            SettingsPage::TagSources => self.tag_source_preferences(cx),
            SettingsPage::CoverSources => self.render_unified_sources("searchCovers", cx),
            SettingsPage::DownloadSources => self.download_source_preferences(cx),
            SettingsPage::Plugins => self.render_packages_page(cx),
            SettingsPage::PluginDetails => self.render_plugin_details(cx),
            SettingsPage::PluginGroup => self.render_package_details_page(cx),
            SettingsPage::AudioOutputs => self.audio_output_preferences(cx),
        };
        div()
            .id("settings-content")
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(32.))
            .pt(px(20.))
            .pb(px(80.))
            .child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(28.))
                    .when(!self.settings.sidebar_open, |d| {
                        d.child(ui::control_track().flex_wrap().max_w_full().children(
                            SettingsPage::visible_pages().into_iter().map(|tab| {
                                ui::track_segment(
                                    match tab {
                                        SettingsPage::General => "tab-general",
                                        SettingsPage::Appearance => "tab-appearance",
                                        SettingsPage::Sources => "tab-sources",
                                        SettingsPage::Plugins => "tab-plugins",
                                        SettingsPage::Downloads => "tab-downloads",
                                        SettingsPage::Tags => "tab-tags",
                                        SettingsPage::AiModels => "tab-ai-models",
                                        SettingsPage::About => "tab-about",
                                        _ => "tab-nested",
                                    },
                                    tab.title(),
                                    tab == page.parent(),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.navigate_settings(tab, cx);
                                    },
                                ))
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
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.navigate_settings(page.parent(), cx);
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme_color(0x85878c, 0x929599))
                                        .child(page.parent().title()),
                                ),
                        )
                    })
                    .child(ui::fade_panel(
                        "settings-subpage-transition",
                        self.anim.settings_seq,
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(28.))
                            .child(
                                div()
                                    .px(px(4.))
                                    .text_size(px(20.))
                                    .line_height(px(27.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(page.title()),
                            )
                            .child(body),
                    ))
                    .when(!self.settings_status.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(4.))
                                .text_size(px(12.))
                                .text_color(theme_color(0x85878c, 0x929599))
                                .child(self.settings_status.clone()),
                        )
                    }),
            )
            .child(div().h(px(24.)).flex_none())
            .map(|d| {
                self.scrollers
                    .settings_form
                    .render("settings-form-scroll", d)
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn numeric_setting_control(
        &self,
        id: &'static str,
        presets: &'static [usize],
        labels: &'static [&'static str],
        current: usize,
        input: &Entity<gpui_component::input::InputState>,
        min: usize,
        max: usize,
        apply: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let apply_input = apply.clone();
        let input_entity = input.clone();
        let selected = presets
            .iter()
            .position(|&v| v == current)
            .unwrap_or(usize::MAX);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .child(self.segmented(
                id,
                labels,
                selected,
                move |this, index, window, cx| {
                    let val = presets[index];
                    input_entity
                        .update(cx, |state, cx| state.set_value(val.to_string(), window, cx));
                    apply(this, val, window, cx);
                },
                cx,
            ))
            .child(div().w(px(58.)).child(TextInput::new(input).h(px(28.))))
            .child(
                ui::icon_button((id, 99usize), "check", "应用自定义数值").on_click(cx.listener({
                    let input_read = input.clone();
                    move |this, _, window, cx| {
                        let raw = input_read.read(cx).value().trim().to_owned();
                        match raw.parse::<usize>() {
                            Ok(val) if (min..=max).contains(&val) => {
                                apply_input(this, val, window, cx);
                            }
                            _ => {
                                this.settings_status = format!("请输入 {min}–{max} 之间的整数");
                                cx.notify();
                            }
                        }
                    }
                })),
            )
    }

    fn concurrency_control(
        &self,
        id: &'static str,
        current: usize,
        matching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = if matching {
            &self.pref_match_concurrency_input
        } else {
            &self.pref_download_concurrency_input
        };
        self.numeric_setting_control(
            id,
            &[1, 4, 8, 16],
            &["1", "4", "8", "16"],
            current,
            input,
            1,
            32,
            move |this, val, _, cx| {
                if matching {
                    this.settings.match_concurrency = val;
                } else {
                    this.settings.download_concurrency = val;
                }
                this.persist_preferences(cx);
            },
            cx,
        )
    }

    fn general_preferences(&self, cx: &mut Context<Self>) -> Div {
        let has_search = crate::plugins::has_music_search_plugin();
        let mut rows: Vec<AnyElement> = vec![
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
                "工作台默认并发数",
                Some("批量动作与流程默认并发数（1–64，可在步骤内覆盖）".into()),
                self.numeric_setting_control(
                    "workbench-default-threads",
                    &[2, 4, 8, 16],
                    &["2", "4", "8", "16"],
                    self.settings.workbench_default_parallelism,
                    &self.pref_workbench_threads_input,
                    1,
                    64,
                    |this, val, _, cx| {
                        this.settings.workbench_default_parallelism = val;
                        this.persist_preferences(cx);
                    },
                    cx,
                ),
            )
            .into_any_element(),
            ui::row(
                "自动检查更新",
                Some("启动时静默检查，发现新版本后在顶栏显示更新胶囊".into()),
                ui::switch("pref-auto-update", self.settings.auto_update).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.settings.auto_update = !this.settings.auto_update;
                        this.persist_preferences(cx);
                    },
                )),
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
        ];
        if cfg!(target_os = "windows") {
            let insert_at = rows.len().saturating_sub(1);
            rows.insert(
                insert_at,
                ui::row(
                    "关闭窗口后驻留后台",
                    Some("最小化到系统托盘并保持后台任务运行".into()),
                    ui::switch("close-to-tray", self.settings.close_to_tray).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.settings.close_to_tray = !this.settings.close_to_tray;
                            this.persist_preferences(cx);
                        },
                    )),
                )
                .into_any_element(),
            );
        }
        let current_audio_label = match self.audition.output_device() {
            Some(name) if self.audio_output_devices.iter().any(|item| item == name) => {
                name.to_owned()
            }
            Some(name) => format!("{name}（当前未连接）"),
            None => "系统默认".to_owned(),
        };
        rows.push(
            ui::navigation_row(
                "general-audio-output-settings",
                "音频输出设备",
                Some(current_audio_label),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.navigate_settings(SettingsPage::AudioOutputs, cx);
            }))
            .into_any_element(),
        );
        if has_search {
            rows.push(
                ui::navigation_row(
                    "general-download-settings",
                    "下载位置",
                    Some(self.settings.download_directory.display().to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.navigate_settings(SettingsPage::Downloads, cx);
                }))
                .into_any_element(),
            );
            rows.push(
                ui::navigation_row(
                    "general-source-settings",
                    "音乐来源",
                    Some("管理已导入的搜索源与排序".into()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.navigate_settings(SettingsPage::Sources, cx);
                }))
                .into_any_element(),
            );
        } else {
            rows.push(
                ui::navigation_row(
                    "general-plugin-onboarding",
                    "扩展包",
                    Some("软件不内置音乐搜索源，前往导入扩展包或订阅以解锁搜索、下载与流程".into()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.navigate_settings(SettingsPage::Plugins, cx);
                }))
                .into_any_element(),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(None, rows))
    }

    fn audio_output_preferences(&self, cx: &mut Context<Self>) -> Div {
        let active_device = self.audition.output_device();
        let disconnected_saved = active_device
            .filter(|saved| !self.audio_output_devices.iter().any(|item| item == *saved))
            .map(str::to_owned);
        let selected_mark = || {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui::tokens::accent())
                        .child("当前使用"),
                )
                .child(ui::icon("check", 16., ui::tokens::accent()))
        };
        let mut device_rows: Vec<AnyElement> =
            Vec::with_capacity(self.audio_output_devices.len() + 3);
        device_rows.push(
            ui::row(
                "系统默认",
                Some("跟随 Windows 默认音频输出设备".into()),
                if active_device.is_none() {
                    selected_mark().into_any_element()
                } else {
                    div().into_any_element()
                },
            )
            .id("audio-device-default")
            .cursor_pointer()
            .when(active_device.is_none(), |d| d.bg(ui::tokens::accent_soft()))
            .hover(|d| {
                d.bg(if active_device.is_none() {
                    ui::tokens::accent_soft()
                } else {
                    theme_rgba(0x00000008, 0xffffff08)
                })
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if this.settings.audio_output_device.is_some() {
                    this.settings.audio_output_device = None;
                    this.persist_preferences(cx);
                    this.settings_status = "已切换为系统默认输出设备（新播放或重播时生效）".into();
                    cx.notify();
                }
            }))
            .into_any_element(),
        );
        if let Some(missing) = disconnected_saved {
            device_rows.push(
                ui::row(
                    missing,
                    Some("已保存的指定设备当前未连接；新播放前请重新连接或改选下方设备".into()),
                    selected_mark(),
                )
                .id("audio-device-missing")
                .bg(ui::tokens::accent_soft())
                .into_any_element(),
            );
        }
        if self.audio_devices_loading && self.audio_output_devices.is_empty() {
            device_rows.push(
                ui::row("正在检测音频输出设备…", None, ui::loading_dots(4.)).into_any_element(),
            );
        } else if self.audio_output_devices.is_empty() {
            device_rows.push(
                ui::row(
                    "未检测到其他独立音频输出设备",
                    Some("点击右上角刷新按钮可重新枚举系统声卡".into()),
                    div(),
                )
                .into_any_element(),
            );
        } else {
            for (index, name) in self.audio_output_devices.iter().cloned().enumerate() {
                let selected = active_device == Some(name.as_str());
                let target = name.clone();
                device_rows.push(
                    ui::row(
                        name,
                        None,
                        if selected {
                            selected_mark().into_any_element()
                        } else {
                            div().into_any_element()
                        },
                    )
                    .id(("audio-device-item", index))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(ui::tokens::accent_soft()))
                    .hover(move |d| {
                        d.bg(if selected {
                            ui::tokens::accent_soft()
                        } else {
                            theme_rgba(0x00000008, 0xffffff08)
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.settings.audio_output_device.as_deref() != Some(target.as_str()) {
                            this.settings.audio_output_device = Some(target.clone());
                            this.persist_preferences(cx);
                            this.settings_status =
                                format!("已选择输出设备「{target}」（新播放或重播时生效）");
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
                );
            }
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme_color(0x85878c, 0x929599))
                            .child("作用于试听栏、歌词预览与鼓点校准；切换后将在下一次开始播放或重播时生效"),
                    )
                    .child(
                        ui::icon_button(
                            "refresh-audio-devices",
                            "refresh-cw",
                            "刷新音频输出设备",
                        )
                        .when(self.audio_devices_loading, |d| {
                            d.opacity(0.35).cursor_default()
                        })
                        .when(!self.audio_devices_loading, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_audio_output_devices(cx);
                            }))
                        }),
                    ),
            )
            .child(ui::group(Some("可用输出设备"), device_rows))
    }

    fn appearance_preferences(&self, cx: &mut Context<Self>) -> Div {
        let selected = match self.settings.appearance {
            settings::Appearance::System => 0,
            settings::Appearance::Light => 1,
            settings::Appearance::Dark => 2,
        };
        let scope = ui::control_track().children(crate::backdrop::GlassScope::ALL.into_iter().map(
            |scope| {
                let active = self.settings.glass_scope == scope;
                ui::track_segment(("glass-scope", scope as u32), scope.label(), active).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.settings.glass_scope = scope;
                        this.settings.glass_sidebar = scope != crate::backdrop::GlassScope::Off;
                        this.sync_appearance(window, cx);
                        this.persist_preferences(cx);
                    }),
                )
            },
        ));
        let material =
            ui::control_track().children(crate::backdrop::BackdropMaterial::ALL.into_iter().map(
                |material| {
                    let active = self.settings.effective_backdrop() == material;
                    ui::track_segment(
                        ("backdrop-material", material as u32),
                        material.label(),
                        active,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.set_backdrop_material(material);
                        this.sync_appearance(window, cx);
                        this.persist_preferences(cx);
                    }))
                },
            ));
        let sidebar_view = cx.entity().downgrade();
        let sidebar_slider = ui::components::slider_control_with_change(
            "slider-sidebar-opacity",
            (f32::from(self.settings.sidebar_opacity) - 8.) / (90. - 8.),
            180.,
            format!("{}%", self.settings.sidebar_opacity),
            move |ratio, window, cx| {
                let value = (8. + ratio * (90. - 8.)).round().clamp(8., 90.) as u8;
                let _ = sidebar_view.update(cx, |this, cx| {
                    if this.settings.sidebar_opacity != value {
                        this.settings.sidebar_opacity = value;
                        this.sync_appearance(window, cx);
                        this.persist_preferences(cx);
                    }
                });
            },
        );
        let canvas_view = cx.entity().downgrade();
        let canvas_slider = ui::components::slider_control_with_change(
            "slider-canvas-opacity",
            (f32::from(self.settings.canvas_opacity) - 20.) / (98. - 20.),
            180.,
            format!("{}%", self.settings.canvas_opacity),
            move |ratio, window, cx| {
                let value = (20. + ratio * (98. - 20.)).round().clamp(20., 98.) as u8;
                let _ = canvas_view.update(cx, |this, cx| {
                    if this.settings.canvas_opacity != value {
                        this.settings.canvas_opacity = value;
                        this.sync_appearance(window, cx);
                        this.persist_preferences(cx);
                    }
                });
            },
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(ui::group(
                Some("界面主题"),
                vec![
                    ui::row(
                        "外观",
                        Some("跟随系统自动切换深浅模式".into()),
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
                    ui::navigation_row(
                        "appearance-theme-gallery",
                        "主题风格库",
                        Some(format!(
                            "{} · 12 套主题与配色预览",
                            self.settings.theme_preset.label()
                        )),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::ThemeGallery, cx);
                    }))
                    .into_any_element(),
                    ui::row(
                        "玻璃侧栏",
                        Some("半透明侧栏透出桌面模糊背景".into()),
                        ui::switch("pref-glass", self.settings.glass_sidebar).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.settings.glass_sidebar = !this.settings.glass_sidebar;
                                this.sync_appearance(window, cx);
                                this.persist_preferences(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                    ui::row(
                        "玻璃范围",
                        Some("选择材质透过整个窗口还是仅作用于侧栏".into()),
                        scope,
                    )
                    .into_any_element(),
                    ui::row(
                        "Windows 材质",
                        Some("Windows 11 原生 Acrylic / Mica / Solid".into()),
                        material,
                    )
                    .into_any_element(),
                    ui::row(
                        "侧栏不透明度",
                        Some("数值越低，侧栏玻璃越通透".into()),
                        sidebar_slider,
                    )
                    .into_any_element(),
                    ui::row(
                        "主画布不透明度",
                        Some("只在全窗玻璃范围生效".into()),
                        canvas_slider,
                    )
                    .into_any_element(),
                    ui::row(
                        "界面动画与动效",
                        Some("关闭可降低界面渲染开销".into()),
                        ui::switch("pref-animations", self.settings.animations_enabled).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.settings.animations_enabled =
                                    !this.settings.animations_enabled;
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

    fn theme_gallery_preferences(&self, cx: &mut Context<Self>) -> Div {
        let current = self.settings.theme_preset;
        let cards = div().w_full().flex().flex_wrap().gap(px(10.)).children(
            settings::ThemePreset::ALL.into_iter().map(|preset| {
                let palette = ui::themes::theme_palette(preset, self.dark_mode);
                let selected = preset == current;
                ui::components::glass_surface(div())
                    .id(SharedString::from(format!("theme-gallery-{preset:?}")))
                    .flex_1()
                    .min_w(px(260.))
                    .p(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .when(selected, |card| {
                        card.border_color(ui::tokens::accent())
                            .bg(ui::tokens::accent_soft())
                    })
                    .hover(|card| card.border_color(ui::tokens::accent()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.theme_preset = preset;
                        this.sync_appearance(window, cx);
                        this.persist_preferences(cx);
                    }))
                    .child(
                        div()
                            .w(px(100.))
                            .h(px(72.))
                            .flex_none()
                            .relative()
                            .overflow_hidden()
                            .rounded(px(9.))
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .bg(gpui::rgb(palette.canvas))
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(px(24.))
                                    .bg(gpui::rgb(palette.sidebar_tint)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(px(32.))
                                    .right(px(8.))
                                    .top(px(13.))
                                    .h(px(7.))
                                    .rounded_full()
                                    .bg(gpui::rgb(palette.accent)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(px(32.))
                                    .right(px(20.))
                                    .top(px(29.))
                                    .h(px(5.))
                                    .rounded_full()
                                    .bg(gpui::rgb(palette.surface_elevated)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(px(32.))
                                    .right(px(14.))
                                    .top(px(40.))
                                    .h(px(5.))
                                    .rounded_full()
                                    .bg(gpui::rgb(palette.surface)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(7.))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ui::tokens::text())
                                            .child(preset.label()),
                                    )
                                    .when(selected, |row| {
                                        row.child(ui::components::status_pill(
                                            "当前",
                                            ui::template_tokens::Tone::Accent,
                                            true,
                                        ))
                                    }),
                            )
                            .child(
                                div().flex().items_center().gap(px(5.)).children(
                                    [
                                        palette.accent,
                                        palette.positive,
                                        palette.warning,
                                        palette.danger,
                                        palette.ai_accent,
                                    ]
                                    .into_iter()
                                    .map(|color| {
                                        div()
                                            .size(px(11.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(ui::tokens::border_soft())
                                            .bg(gpui::rgb(color))
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(ui::tokens::text_secondary())
                                            .child(if self.dark_mode {
                                                "深色"
                                            } else {
                                                "浅色"
                                            }),
                                    )
                                    .child(
                                        div().size(px(3.)).rounded_full().bg(ui::tokens::border()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(ui::tokens::text_secondary())
                                            .child("即时预览"),
                                    ),
                            ),
                    )
            }),
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(ui::group(
                Some("主题风格库"),
                vec![
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(12.))
                        .child(cards)
                        .into_any_element(),
                ],
            ))
    }

    fn appearance_preview(&self) -> Div {
        // A compact live sample uses the active palette and reflects glass vs solid sidebar.
        let glass = self.settings.glass_sidebar;
        let palette = ui::themes::theme_palette(self.settings.theme_preset, self.dark_mode);
        div()
            .w_full()
            .h(px(210.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme_rgba(0x00000010, 0xffffff14))
            .overflow_hidden()
            .flex()
            .bg(gpui::linear_gradient(
                135.,
                gpui::linear_color_stop(gpui::rgb(0x6fb1fc), 0.),
                gpui::linear_color_stop(gpui::rgb(0xf4a9c8), 1.),
            ))
            .child(
                div()
                    .relative()
                    .w(px(148.))
                    .h_full()
                    .bg(ui::template_tokens::sidebar_glass_bg())
                    .border_r_1()
                    .border_color(theme_rgba(0x00000016, 0xffffff18))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .p(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(ui::icon(
                                "panel-left-close",
                                17.,
                                if glass {
                                    theme_color(0x3a3d45, 0xc7cbd4)
                                } else {
                                    theme_color(0x66696e, 0xb8babc)
                                },
                            ))
                            .child(
                                div()
                                    .h(px(26.))
                                    .rounded(px(7.))
                                    .border_1()
                                    .border_color(if glass {
                                        theme_rgba(0xffffffe0, 0xffffff24)
                                    } else {
                                        transparent_black().into()
                                    })
                                    .bg(if glass {
                                        theme_rgba(0xffffffcc, 0xffffff20)
                                    } else {
                                        theme_rgba(0x0000000e, 0xffffff14)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(7.))
                                    .child(ui::icon(
                                        "search",
                                        14.,
                                        if glass {
                                            theme_color(0x16181c, 0xf6f7f9)
                                        } else {
                                            theme_color(0x66696e, 0xb8babc)
                                        },
                                    ))
                                    .child(div().text_size(px(11.)).child("音乐搜索")),
                            )
                            .child(
                                div()
                                    .h(px(6.))
                                    .w(px(90.))
                                    .rounded_full()
                                    .bg(theme_rgba(0x00000016, 0xffffff1c)),
                            )
                            .child(
                                div()
                                    .h(px(6.))
                                    .w(px(70.))
                                    .rounded_full()
                                    .bg(theme_rgba(0x00000016, 0xffffff1c)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .bg(ui::template_tokens::canvas_glass_bg())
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
                        ["本地曲库", "歌词打轴", "自动化"].into_iter().map(|label| {
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .text_size(px(10.))
                                .bg(gpui::rgb(palette.surface))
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
                Some("来源插件"),
                vec![
                    ui::navigation_row(
                        "sources-open-plugins",
                        "管理音源插件",
                        Some("导入或配置 LX / ChKSz 等外部音源".into()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::Plugins, cx);
                    }))
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                Some("搜索排序"),
                vec![
                    ui::row(
                        "排序方式",
                        None,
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
                        Some("开关插件与调整搜索优先级".into()),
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
        let defaults = settings::AppSettings::default();
        let adv_customized =
            usize::from(self.settings.download_concurrency != defaults.download_concurrency)
                + usize::from(self.settings.download_connections != defaults.download_connections)
                + usize::from(self.settings.match_concurrency != defaults.match_concurrency);
        let adv_summary = format!(
            "下载并发 {} · {} 连接 · 匹配并发 {}",
            self.settings.download_concurrency,
            self.settings.download_connections,
            self.settings.match_concurrency
        );
        let adv_header = ui::advanced_toggle_row(
            "pref-download-advanced-toggle",
            "高级配置",
            adv_summary,
            adv_customized,
            false,
            self.pref_download_show_advanced,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.pref_download_show_advanced = !this.pref_download_show_advanced;
            cx.notify();
        }));
        let adv_rows = vec![
            ui::row(
                "同时下载歌曲数",
                Some("同时进行下载与标签补全的任务上限".into()),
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
                Some("大于 2 MB 且支持 Range 时分段并发（1–16）".into()),
                self.numeric_setting_control(
                    "download-connections",
                    &[1, 4, 8, 16],
                    &["1", "4", "8", "16"],
                    self.settings.download_connections,
                    &self.pref_download_connections_input,
                    1,
                    16,
                    |this, val, _, cx| {
                        this.settings.download_connections = val;
                        this.persist_preferences(cx);
                    },
                    cx,
                ),
            )
            .into_any_element(),
            ui::row(
                "同时匹配歌曲数",
                Some("批量自动匹配的并发任务上限".into()),
                self.concurrency_control(
                    "match-parallel",
                    self.settings.match_concurrency,
                    true,
                    cx,
                ),
            )
            .into_any_element(),
        ];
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
                        "自动匹配标签",
                        Some("下载完成后自动补全元数据与歌词".into()),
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
            .child(self.download_naming_preferences(cx))
            .child(ui::advanced_section(
                adv_header,
                self.pref_download_show_advanced,
                adv_rows,
            ))
            .child(ui::group(
                Some("标签与歌词"),
                vec![
                    ui::navigation_row(
                        "download-tag-settings",
                        "保存方式",
                        Some("配置内嵌歌词与 LRC 文件策略".into()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_settings(SettingsPage::Tags, cx);
                    }))
                    .into_any_element(),
                ],
            ))
    }

    pub(crate) fn save_download_filename_template(&mut self, cx: &mut Context<Self>) {
        self.settings.download_filename_template = self
            .pref_filename_template_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        self.persist_preferences(cx);
    }

    fn download_naming_preferences(&self, cx: &mut Context<Self>) -> Div {
        use crate::{domain, settings::DownloadFolderMode};
        let template = self.pref_filename_template_input.read(cx).value();
        let sample = domain::Song {
            provider_id: "chksz",
            platform: "wy",
            source_name: "网易云",
            id: String::new(),
            title: "夜航".into(),
            artist: "林声".into(),
            album: "海岸线".into(),
            duration_seconds: None,
            cover_url: None,
        };
        let folder_mode = self.settings.download_folder_mode;
        let preview =
            domain::download_relative_path(&sample, "flac", "flac", &template, folder_mode);
        ui::group(
            Some("文件命名"),
            vec![
                div()
                    .p_3()
                    .relative()
                    .children(ui::layout_probe("download-naming"))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().flex_wrap().gap_2().children(
                        domain::FILENAME_PRESETS.iter().enumerate().map(
                            |(index, &(name, preset))| {
                                ui::choice_chip(
                                    ("filename-preset", index),
                                    name,
                                    template.as_str() == preset,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.pref_filename_template_input.update(
                                            cx,
                                            |input, cx| {
                                                input.set_value(preset, window, cx);
                                            },
                                        );
                                        this.save_download_filename_template(cx);
                                    },
                                ))
                            },
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(TextInput::new(&self.pref_filename_template_input)),
                            )
                            .child(
                                ui::icon_button_primary(
                                    "save-filename-template",
                                    "save",
                                    "保存文件名模板",
                                    true,
                                )
                                .size(px(ui::metrics::CONTROL_H))
                                .relative()
                                .children(ui::layout_probe("download-save-template"))
                                .on_click(cx.listener(
                                    |this, _, _, cx| this.save_download_filename_template(cx),
                                )),
                            ),
                    )
                    .child(
                        div().flex().flex_wrap().gap_2().children(
                            ["{title}", "{artist}", "{album}", "{quality}", "{source}"]
                                .into_iter()
                                .enumerate()
                                .map(|(index, token)| {
                                    ui::choice_chip(("filename-token", index), token, false)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pref_filename_template_input.update(
                                                cx,
                                                |input, cx| {
                                                    input.set_value(
                                                        format!("{}{token}", input.value()),
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            );
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .child(crate::workspace::label("目录组织"))
                    .child(
                        div().flex().flex_wrap().gap_2().children(
                            [
                                (DownloadFolderMode::Flat, "平铺"),
                                (DownloadFolderMode::ByArtist, "按歌手"),
                                (DownloadFolderMode::ByArtistAlbum, "按歌手/专辑"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(index, (mode, title))| {
                                ui::choice_chip(
                                    ("download-folder-mode", index),
                                    title,
                                    mode == folder_mode,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.download_folder_mode = mode;
                                        this.persist_preferences(cx);
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(crate::workspace::label(format!(
                        "示例路径 · {}",
                        preview.display()
                    )))
                    .into_any_element(),
            ],
        )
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
            (2, "匹配后自动繁转简", self.settings.lyric_auto_simplify),
            (
                3,
                "清理作词/作曲冗余头行",
                self.settings.lyric_strip_credits,
            ),
        ] {
            rows.push(
                ui::row(
                    title,
                    None,
                    ui::switch(("lyric-aux", id), on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            match id {
                                0 => {
                                    this.settings.lyric_translation =
                                        !this.settings.lyric_translation;
                                }
                                1 => {
                                    this.settings.lyric_romanization =
                                        !this.settings.lyric_romanization;
                                }
                                2 => {
                                    this.settings.lyric_auto_simplify =
                                        !this.settings.lyric_auto_simplify;
                                }
                                _ => {
                                    this.settings.lyric_strip_credits =
                                        !this.settings.lyric_strip_credits;
                                }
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
                        Some("启用来源并调整同分优先级".into()),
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
                            "已启用 {} 个来源",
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
                    .child("按优先级顺序匹配，格式遵循全局歌词偏好"),
            )
            .child(self.render_unified_sources("getLyrics", cx))
            .child(ui::group(
                Some("服务凭据"),
                vec![
                    ui::row(
                        "LrcShare 凭据",
                        Some("存于系统凭据库；留空保存即可清除".into()),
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
                let mut rows: Vec<AnyElement> = vec![
                    div()
                        .relative()
                        .children(ui::layout_probe("match-field-grid"))
                        .p_4()
                        .flex()
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_1()
                        .children((0..library::MetadataField::COUNT).map(|index| {
                            ui::checkbox(
                                ("match-field-setting", index),
                                library::MetadataField::LABELS[index],
                                self.settings.match_fields[index],
                            )
                            .w(px(116.))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings.match_fields[index] =
                                        !this.settings.match_fields[index];
                                    this.persist_preferences(cx);
                                },
                            ))
                        }))
                        .into_any_element(),
                ];
                rows.push(
                    ui::row(
                        "覆盖已有标签",
                        Some("关闭时仅填充空白字段（单项覆盖除外）".into()),
                        ui::switch(
                            "overwrite-existing-tags",
                            self.settings.overwrite_existing_tags,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.overwrite_existing_tags =
                                !this.settings.overwrite_existing_tags;
                            this.persist_preferences(cx);
                        })),
                    )
                    .into_any_element(),
                );
                rows
            }))
            .child(self.lyric_search_preferences(cx))
            .child(ui::group(
                Some("歌词保存"),
                vec![
                    ui::row(
                        "同时匹配歌曲数",
                        Some("批量匹配并发任务上限".into()),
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
                        Some("写入音频文件内置歌词标签".into()),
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
                        Some("在歌曲旁生成同名 .lrc 文件".into()),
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
                        Some("跳转曲库编辑单曲字段".into()),
                        ui::icon_button("settings-open-library", "library", "打开曲库").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.page = Page::Library;
                                cx.notify();
                            }),
                        ),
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
                        .child("未开启下载自动匹配，可在「下载」中启用"),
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
                        "暂无音乐文件夹",
                        "添加音乐文件夹后自动扫描入库",
                    ))
                    .into_any_element(),
            );
        } else {
            for (position, folder) in self.settings.library_folders.iter().enumerate() {
                let name = folder
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "音乐文件夹".into());
                let path = folder.path.clone();
                let collapsed = self.library_folder_collapsed.contains(&path);
                let toggle_path = path.clone();
                let scan_path = path.clone();
                let match_path = path.clone();
                let remove_path = path.clone();
                let full_path = folder.path.display().to_string();
                rows.push(
                    div()
                        .id(("library-folder-section", position))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(8.))
                        .bg(ui::tokens::subtle())
                        .border_b_1()
                        .border_color(ui::tokens::border_soft())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if !this.library_folder_collapsed.remove(&toggle_path) {
                                            this.library_folder_collapsed
                                                .insert(toggle_path.clone());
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
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .truncate()
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(ui::tokens::text_tertiary())
                                                .truncate()
                                                .child(full_path),
                                        ),
                                ),
                        )
                        .child(
                            ui::icon_button(
                                ("remove-library-folder", position),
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
                if collapsed {
                    continue;
                }
                let mut nested = div()
                    .w_full()
                    .pl(px(42.))
                    .border_l_1()
                    .border_color(ui::tokens::border_soft())
                    .flex()
                    .flex_col();
                nested = nested.child(
                    ui::row(
                        "自动扫描",
                        Some("扫描并纳入曲库".into()),
                        ui::switch(("folder-auto-scan", position), folder.auto_scan).on_click(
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
                nested = nested.child(
                    ui::row(
                        "自动匹配标签",
                        Some("新文件进入后自动补全标签".into()),
                        ui::switch(("folder-auto-match", position), folder.auto_match).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(item) = this
                                    .settings
                                    .library_folders
                                    .iter_mut()
                                    .find(|item| item.path == match_path)
                                {
                                    item.auto_match = !item.auto_match;
                                }
                                this.settings.auto_tag_new_files = this
                                    .settings
                                    .library_folders
                                    .iter()
                                    .any(|folder| folder.auto_match);
                                this.watch_attempts.clear();
                                this.persist_preferences(cx);
                                this.scan_library(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                );
                rows.push(nested.into_any_element());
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
                .gap(px(10.))
                .child(
                    ui::icon_button_primary("add-library-folder", "plus", "添加音乐文件夹", true)
                        .size(px(ui::metrics::CONTROL_H))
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
                        .child("添加后立即扫描（不常驻监视变化）"),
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
                            .size(px(72.))
                            .rounded(px(16.))
                            .overflow_hidden()
                            .shadow_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(img(ui::app_icon_image()).size_full()),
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
                            .child("音乐管理、标签整理、歌词打轴与自动化工作台"),
                    ),
            )
            .child(self.about_update_section(cx))
            .child(self.about_changelog_section(cx))
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "项目主页",
                        Some("github.com/Starway-air/MusicD".into()),
                        ui::button("open-repo", "打开").on_click(|_, _, cx| {
                            cx.open_url("https://github.com/Starway-air/MusicD");
                        }),
                    )
                    .into_any_element(),
                ],
            ))
            .child(ui::group(
                None,
                vec![
                    ui::row(
                        "开源许可",
                        Some("界面组件改编自 quiet.md；图标来自 Lucide".into()),
                        ui::icon_button_active(
                            "show-open-source-licenses",
                            if self.show_licenses {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            if self.show_licenses {
                                "收起开源许可"
                            } else {
                                "展开查看开源许可"
                            },
                            self.show_licenses,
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
                d.child(ui::fade_panel(
                    "about-licenses-panel",
                    0,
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
                ))
            })
    }

    /// quiet.md-style single-row software update card: shows current state and the one next step.
    fn about_update_section(&self, cx: &mut Context<Self>) -> Div {
        use crate::update::UpdateState;
        let (title, detail): (String, Option<String>) = match &self.update_state {
            UpdateState::Idle => ("软件更新".into(), None),
            UpdateState::Unsupported => (
                "软件更新".into(),
                Some("当前版本不能自动更新，请前往 GitHub Releases 下载新版本。".into()),
            ),
            UpdateState::Checking => ("正在检查更新…".into(), None),
            UpdateState::Current => ("已是最新版本".into(), None),
            UpdateState::Available(info) => (format!("新版本 v{} 可用", info.version), None),
            UpdateState::Downloading {
                info,
                downloaded,
                total,
            } => {
                let pct = if *total > 0 {
                    ((*downloaded as f64 / *total as f64) * 100.).clamp(0., 100.)
                } else {
                    0.
                };
                (format!("正在下载 v{}… {:.0}%", info.version, pct), None)
            }
            UpdateState::Ready { info, .. } => (
                format!("v{} 已准备好", info.version),
                Some("重启后完成更新。".into()),
            ),
            UpdateState::Installing(info) => (format!("v{} 将在退出后安装", info.version), None),
            UpdateState::Failed(err) => ("更新失败".into(), Some(err.clone())),
        };
        let control: Option<AnyElement> = match &self.update_state {
            UpdateState::Checking
            | UpdateState::Downloading { .. }
            | UpdateState::Installing(_) => None,
            UpdateState::Available(_) => Some(
                ui::button("update-download", "下载更新")
                    .on_click(cx.listener(|this, _, _, cx| this.download_app_update(cx)))
                    .into_any_element(),
            ),
            UpdateState::Ready { .. } => Some(
                ui::button("update-install", "重启以更新")
                    .on_click(cx.listener(|this, _, _, cx| this.install_app_update(cx)))
                    .into_any_element(),
            ),
            UpdateState::Unsupported => Some(
                ui::button("update-open-releases", "下载")
                    .on_click(|_, _, cx| {
                        cx.open_url("https://github.com/Starway-air/MusicD/releases/latest");
                    })
                    .into_any_element(),
            ),
            UpdateState::Idle | UpdateState::Current | UpdateState::Failed(_) => Some(
                ui::button("update-check", "检查更新")
                    .on_click(cx.listener(|this, _, _, cx| this.check_app_update(true, cx)))
                    .into_any_element(),
            ),
        };
        ui::group(
            None,
            vec![ui::row(title, detail, div().children(control)).into_any_element()],
        )
    }

    fn about_changelog_section(&self, cx: &mut Context<Self>) -> Div {
        const RELEASES: &[(&str, &str, &[&str])] = &[
            (
                "1.1.5",
                "2026-12",
                &[
                    "侧栏顶栏重构：收起时显示应用图标并在悬停切换展开图标；展开时统一标题栏与 Ctrl+K 快捷搜索入口",
                    "曲库体检筛选折叠为单图标下拉菜单，界面更简洁",
                    "借鉴 quiet.md：启用 Release 体积优化（opt-level = \"s\"）、记住窗口最大化与还原尺寸",
                    "更新调度升级为前台 1h / 后台 6h，下载就绪后弹出常驻重启提示卡，关于页新增可折叠更新日志",
                ],
            ),
            (
                "1.1.4",
                "2026-12",
                &[
                    "工作台失败步骤支持一键 AI 诊断修复，未配置 AI 时一键复制诊断提示词",
                    "新增曲库体检与重复文件检测、FFT 无损频谱检测、按文件名提取标签",
                    "新增 Ctrl+K 全局命令面板、下载队列持久化、扩展歌单解析与歌词简繁/去制作人信息后处理",
                ],
            ),
            (
                "1.1.3",
                "2026-12",
                &[
                    "歌单批量下载流程全面优化：网易云完整曲目补全、纯文本歌单导入与跨源多候选兜底",
                    "新增按歌单分目录归档与 M3U8 导出、记忆上次运行参数、失败曲目一键重试",
                ],
            ),
            (
                "1.1.2",
                "2026-12",
                &[
                    "新增更新胶囊液面波浪进度动画，对齐 quiet.md 交互",
                    "修复双击流程误生成草稿的问题，补充真实插件错误透传与 AI 音源诊断工具",
                ],
            ),
            (
                "1.1.1",
                "2026-12",
                &[
                    "流程与动作参数支持中文显示别名映射",
                    "修复设置页说明文字误截断与关于页图标显示，支持应用单实例限制",
                ],
            ),
            (
                "1.1.0",
                "2026-12",
                &[
                    "应用内更新重启防卡死优化，对齐 quiet.md 单行更新面板",
                    "补齐工作台目录监听/定时触发、动作安全隔离与动态插件运行时能力",
                ],
            ),
        ];

        let current_ver = env!("CARGO_PKG_VERSION");
        let muted = theme_color(0x85878c, 0x929599);
        let ink = theme_color(0x25272b, 0xf1f2f3);

        let rows: Vec<AnyElement> = RELEASES
            .iter()
            .map(|(ver, date, notes)| {
                let ver_owned = (*ver).to_string();
                let expanded = self.changelog_expanded.contains(*ver);
                let is_current = *ver == current_ver;
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(SharedString::from(format!("changelog-row-{ver}")))
                            .w_full()
                            .px(px(14.))
                            .py(px(11.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme_rgba(0x00000008, 0xffffff08)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.changelog_expanded.remove(&ver_owned) {
                                    this.changelog_expanded.insert(ver_owned.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ink)
                                            .child(format!("v{ver}")),
                                    )
                                    .child(div().text_size(px(12.)).text_color(muted).child(*date))
                                    .when(is_current, |d| {
                                        d.child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.))
                                                .rounded(px(999.))
                                                .bg(theme_rgba(0x3a85f71a, 0x80aef924))
                                                .text_size(px(11.))
                                                .text_color(theme_color(0x2d6fd6, 0x9ac0fb))
                                                .child("当前版本"),
                                        )
                                    }),
                            )
                            .child(ui::icon(
                                if expanded {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                14.,
                                muted,
                            )),
                    )
                    .when(expanded, |d| {
                        d.child(
                            div()
                                .px(px(16.))
                                .pb(px(12.))
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .children(notes.iter().map(|line| {
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap(px(8.))
                                        .text_size(px(12.5))
                                        .line_height(px(18.))
                                        .text_color(muted)
                                        .child(div().child("•"))
                                        .child(div().flex_1().min_w_0().child(*line))
                                })),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        ui::group(Some("更新日志"), rows)
    }
}
