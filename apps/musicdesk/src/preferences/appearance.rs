use super::SettingsPage;
use crate::{
    MusicDesk,
    backdrop::{BackdropMaterial, GlassScope},
    settings::{self, Appearance},
    ui::{self, components, themes},
};
use gpui::{prelude::*, *};
use std::time::Duration;

impl MusicDesk {
    fn save_appearance(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = settings::save_settings(&self.settings) {
            self.settings_status = format!("保存外观设置失败：{error}");
            cx.notify();
        }
    }

    fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_appearance_save = None;
        self.settings_status.clear();
        self.sync_appearance(window, cx);
        self.save_appearance(cx);
    }

    fn preview_opacity(&mut self, cx: &mut Context<Self>) {
        self.settings.sync_visuals(self.active_backdrop);
        // Replacing the task cancels the previous timer. Always save the latest settings.
        self.pending_appearance_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let _ = this.update(cx, |this, cx| this.save_appearance(cx));
        }));
        cx.notify();
    }

    pub(super) fn appearance_preferences(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.settings;
        let modes = [Appearance::System, Appearance::Light, Appearance::Dark];
        let selected = modes
            .iter()
            .position(|mode| *mode == settings.appearance)
            .unwrap_or(0);
        let mode = self.segmented(
            "appearance",
            &["跟随系统", "浅色", "深色"],
            selected,
            move |this, index, window, cx| {
                this.settings.appearance = modes[index];
                this.apply_appearance(window, cx);
            },
            cx,
        );
        let scope = settings.glass_scope;
        let glass_summary = if cfg!(windows) && scope != GlassScope::Off {
            format!(
                "{} · {}",
                scope.label(),
                settings.effective_backdrop().label()
            )
        } else {
            scope.label().to_owned()
        };
        let entry = |page: SettingsPage, detail: String, summary: String| {
            components::subpage_entry(page.title(), page.icon(), page.title(), detail, summary)
                .on_click(cx.listener(move |this, _, _, cx| this.navigate_settings(page, cx)))
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(entry(
                SettingsPage::ThemeGallery,
                format!("{} 套配色，支持浅色和深色模式", themes::PRESETS.len()),
                settings.theme_preset.label().into(),
            ))
            .child(entry(
                SettingsPage::Glass,
                "调整玻璃范围、侧栏和主画布的不透明度".into(),
                glass_summary,
            ))
            .child(ui::group(
                None,
                vec![
                    ui::row("主题模式", None, mode).into_any_element(),
                    ui::row(
                        "界面动效",
                        Some("控制页面切换、弹窗和控件动画".into()),
                        ui::switch("pref-animations", settings.animations_enabled).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings.animations_enabled =
                                    !this.settings.animations_enabled;
                                this.sync_motion();
                                this.save_appearance(cx);
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element(),
                ],
            ))
    }

    pub(super) fn theme_gallery_preferences(&self, cx: &mut Context<Self>) -> Div {
        div().w_full().flex().flex_wrap().gap(px(12.)).children(
            themes::PRESETS
                .into_iter()
                .enumerate()
                .map(|(index, preset)| {
                    components::theme_card(
                        ("theme-preset", index),
                        preset.label(),
                        themes::theme_palette(preset, self.dark_mode),
                        self.settings.theme_preset == preset,
                    )
                    .relative()
                    .when(cfg!(debug_assertions), |d| {
                        d.children(ui::layout_probe(format!("theme-card-{index}")))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.theme_preset = preset;
                        this.apply_appearance(window, cx);
                    }))
                }),
        )
    }

    pub(super) fn glass_preferences(&self, cx: &mut Context<Self>) -> Div {
        let scope = self.settings.glass_scope;
        let scopes = ui::control_track().children(GlassScope::ALL.into_iter().map(|value| {
            ui::track_segment(("glass-scope", value as u32), value.label(), scope == value)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings.set_glass_scope(value);
                    this.apply_appearance(window, cx);
                }))
        }));
        let mut rows = vec![ui::row("玻璃范围", None, scopes).into_any_element()];
        if cfg!(windows) {
            let materials =
                ui::control_track().children(BackdropMaterial::ALL.into_iter().map(|value| {
                    ui::track_segment(
                        ("backdrop-material", value as u32),
                        value.label(),
                        self.settings.effective_backdrop() == value,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.set_backdrop_material(value);
                        this.apply_appearance(window, cx);
                    }))
                }));
            rows.push(ui::row(
                "Windows 材质",
                Some("亚克力（Acrylic）模糊窗口后的内容，云母（Mica）和深云母（Mica Alt）使用壁纸色调。选择纯色会关闭玻璃。".into()),
                materials,
            ).into_any_element());
        }

        if scope != GlassScope::Off {
            let note = match self.active_backdrop {
                Some(crate::backdrop::BackdropStrategy::Solid) => {
                    Some("系统透明效果已关闭或当前设备不支持，窗口暂用纯色。")
                }
                Some(
                    crate::backdrop::BackdropStrategy::Win10BlurBehind
                    | crate::backdrop::BackdropStrategy::Win10Acrylic,
                ) => Some("当前使用兼容模糊效果，系统会适当加深底色以保持文字清晰。"),
                _ => None,
            };
            if let Some(note) = note {
                rows.push(
                    div()
                        .px(px(14.))
                        .py(px(10.))
                        .text_size(px(12.))
                        .text_color(ui::tokens::text_secondary())
                        .child(note)
                        .into_any_element(),
                );
            }
        }
        let opacity = |sidebar: bool| {
            let (id, value, range) = if sidebar {
                ("sidebar-opacity", self.settings.sidebar_opacity, 8..=90)
            } else {
                ("canvas-opacity", self.settings.canvas_opacity, 20..=98)
            };
            let view = cx.weak_entity();
            components::slider_with_input(id, value.into(), range, "%", move |next, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    let slot = if sidebar {
                        &mut this.settings.sidebar_opacity
                    } else {
                        &mut this.settings.canvas_opacity
                    };
                    if i32::from(*slot) != next {
                        *slot = next as u8;
                        this.preview_opacity(cx);
                    }
                });
            })
            .min_h(px(ui::metrics::CONTROL_H))
        };
        let inactive = |note: &'static str| {
            div()
                .min_h(px(ui::metrics::CONTROL_H))
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(ui::tokens::text_secondary())
                .child(note)
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(ui::group(None, rows))
            .child(ui::group(
                Some("不透明度"),
                vec![
                    ui::row(
                        "侧栏",
                        Some("可调范围为 8% 到 90%，默认 28%".into()),
                        if scope == GlassScope::Off {
                            inactive("开启玻璃后可调")
                        } else {
                            opacity(true)
                        },
                    )
                    .into_any_element(),
                    ui::row(
                        "主画布",
                        Some("仅全窗生效，可调范围为 20% 到 98%，默认 64%".into()),
                        if scope == GlassScope::FullWindow {
                            opacity(false)
                        } else {
                            inactive("选择全窗后可调")
                        },
                    )
                    .into_any_element(),
                ],
            ))
    }
}
