use super::{change, import, import_confirmed, update_due};
use crate::ui;
use crate::{preferences::SettingsPage, *};
use anyhow::{Context as _, Result, bail};
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;
use serde_json::Value;
impl MusicDesk {
    pub(crate) fn plugin_import(&mut self, input: String, cx: &mut Context<Self>) {
        if self.plugin_busy {
            return;
        }
        self.plugin_busy = true;
        self.plugin_downgrade_pending.clear();
        self.plugin_downgrade_message.clear();
        self.settings_status = "正在导入并检查插件…".into();
        let inputs = if input.trim_start().starts_with("http")
            && input.lines().all(|l| {
                l.trim().is_empty()
                    || l.trim().starts_with("https://")
                    || l.trim().starts_with("http://")
            }) {
            input
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            vec![input]
        };
        self.plugin_import_many_task(inputs, cx);
    }
    fn plugin_import_many_task(&mut self, inputs: Vec<String>, cx: &mut Context<Self>) {
        let task = self.runtime.spawn(async move {
            let mut total = 0;
            let mut failures = 0;
            let mut pending = Vec::new();
            let mut downgrade_messages = Vec::new();
            for input in inputs {
                match import(input.clone()).await {
                    Ok(n) => total += n,
                    Err(error) if error.to_string().starts_with("VERSION_DOWNGRADE:") => {
                        downgrade_messages.push(
                            error
                                .to_string()
                                .trim_start_matches("VERSION_DOWNGRADE:")
                                .to_owned(),
                        );
                        pending.push(input);
                    }
                    Err(_) => failures += 1,
                }
            }
            (total, failures, pending, downgrade_messages.join("；"))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.plugin_busy = false;
                this.settings_status = match result {
                    Ok((n, failed, pending, message)) => {
                        this.plugin_downgrade_pending = pending;
                        this.plugin_downgrade_message = message;
                        format!("已导入 {n} 个来源，失败 {failed} 项；已接入对应来源设置")
                    }
                    _ => "导入失败，请检查文件、地址、网络或协议版本；已有来源未被替换".into(),
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn plugin_confirm_downgrade(&mut self, cx: &mut Context<Self>) {
        if self.plugin_busy || self.plugin_downgrade_pending.is_empty() {
            return;
        }
        self.plugin_busy = true;
        let inputs = std::mem::take(&mut self.plugin_downgrade_pending);
        self.plugin_downgrade_message.clear();
        let task = self.runtime.spawn(async move {
            let mut total = 0;
            let mut failures = 0;
            for input in inputs {
                match import_confirmed(input).await {
                    Ok(count) => total += count,
                    Err(_) => failures += 1,
                }
            }
            (total, failures)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.plugin_busy = false;
                this.settings_status = match result {
                    Ok((count, 0)) => format!("已覆盖安装 {count} 个来源"),
                    Ok((count, failed)) => format!("已覆盖 {count} 个来源，失败 {failed} 项"),
                    Err(_) => "低版本覆盖安装失败，原有来源保持不变".into(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn plugin_pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.plugin_busy || self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window).add_filter("来源插件", &["js", "zip"]);
        cx.spawn(async move |this, cx| {
            let files = dialog.pick_files().await;
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(files) = files {
                    this.plugin_busy = true;
                    this.plugin_import_many_task(
                        files
                            .into_iter()
                            .map(|f| f.path().display().to_string())
                            .collect(),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn render_plugin_preferences(&self, cx: &mut Context<Self>) -> Div {
        let plugins = super::summaries().plugins;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::group(Some("导入来源"), vec![
                div()
                    .px(px(16.))
                    .py(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(crate::workspace::label("支持 LX .js、Lyrico ZIP 和订阅目录；导入即运行来源代码"))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                            .border_1()
                            .border_color(ui::tokens::border_soft())
                            .bg(ui::tokens::subtle())
                            .px(px(10.))
                            .py(px(8.))
                            .child(TextInput::new(&self.plugin_input).h(px(64.))),
                    )
                    .child(div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::button("plugin-import-url", if self.plugin_busy { "处理中…" } else { "导入 / 订阅" })
                            .when(!self.plugin_busy, |d| d.on_click(cx.listener(|this, _, _, cx| {
                                this.plugin_import(this.plugin_input.read(cx).value().to_string(), cx);
                            }))))
                        .child(ui::icon_button("plugin-import-file", "file-input", "导入本地 JS / ZIP")
                            .on_click(cx.listener(|this, _, window, cx| this.plugin_pick_file(window, cx))))
                        .child(ui::icon_button("plugin-import-clipboard", "plus", "从剪贴板导入地址或 LX 脚本")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                                    this.plugin_import(text, cx);
                                }
                            })))
                        .child(ui::icon_button(
                            "plugin-update",
                            "refresh-cw",
                            if self.plugin_busy { "正在更新插件" } else { "检查订阅更新" },
                        )
                            .when(!self.plugin_busy, |d| d.on_click(cx.listener(|this, _, _, cx| {
                                this.plugin_busy = true;
                                let task = this.runtime.spawn(update_due(true));
                                cx.spawn(async move |this, cx| {
                                    let result = task.await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.plugin_busy = false;
                                        this.settings_status = match result {
                                            Ok(Ok(n)) => format!("更新完成，替换 {n} 个来源；失败项保留旧版"),
                                            _ => "检查更新失败，已保留旧版".into(),
                                        };
                                        cx.notify();
                                    });
                                }).detach();
                                cx.notify();
                            }))))
                            .when(self.plugin_busy, |d| d.opacity(0.35).cursor_default())
                    )
                    .into_any_element(),
            ]))
            .when(!self.plugin_downgrade_pending.is_empty(), |d| {
                d.child(ui::group(
                    Some("版本确认"),
                    vec![
                        div()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(crate::workspace::label("检测到本地文件版本低于已安装版本"))
                            .child(crate::workspace::label(self.plugin_downgrade_message.clone()))
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(ui::button("cancel-plugin-downgrade", "取消").on_click(cx.listener(|this, _, _, cx| {
                                        this.plugin_downgrade_pending.clear();
                                        this.plugin_downgrade_message.clear();
                                        cx.notify();
                                    })))
                                    .child(ui::primary_button("confirm-plugin-downgrade", "replace", "仍然覆盖").on_click(cx.listener(|this, _, _, cx| {
                                        this.plugin_confirm_downgrade(cx);
                                    }))),
                            )
                            .into_any_element(),
                    ],
                ))
            })
            .when(plugins.is_empty(), |d| d.child(crate::workspace::label("尚未导入插件。可粘贴 LX 脚本地址或 Lyrico 仓库地址订阅。")))
            .children({
                let mut groups = std::collections::BTreeMap::<String, Vec<super::Plugin>>::new();
                for p in plugins { groups.entry(p.group_key()).or_default().push(p); }
                groups.into_iter().enumerate().map(|(i, (key, rows))| {
                    let title = rows[0].group_name();
                    let capabilities = [ ("musicUrl", "下载"), ("searchSongs", "标签"), ("getLyrics", "歌词"), ("searchCovers", "封面") ].into_iter().filter(|(cap,_)| rows.iter().any(|p| p.capabilities.iter().any(|c| c == cap))).map(|(_,s)| s).collect::<Vec<_>>().join(" / ");
                    let errors = rows.iter().filter(|p| p.last_error.is_some()).count();
                    ui::row(title, Some(format!("{} 个插件 · {}{}", rows.len(), capabilities, if errors > 0 { format!(" · {errors} 项更新失败") } else { String::new() })), ui::icon("chevron-right", 16., crate::workspace::muted()))
                    .id(ElementId::Name(format!("plugin-package-{i}").into())).cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.plugin_selected_group = Some(key.clone());
                        this.plugin_interval.update(cx, |s,cx| s.set_value(rows[0].interval_hours.to_string(), window, cx));
                        this.navigate_settings(SettingsPage::PluginGroup, cx);
                    }))
                })
            })
    }
    fn render_plugin_row(
        &self,
        i: usize,
        p: super::Plugin,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let details_id = p.id.clone();
        let toggle_id = p.id.clone();
        let update_id = p.id.clone();
        let subtitle = format!(
            "{} · v{} · {}{}",
            p.id,
            p.version,
            p.capabilities
                .iter()
                .map(|c| match c.as_str() {
                    "musicUrl" => "下载",
                    "searchSongs" => "标签",
                    "getLyrics" => "歌词",
                    "searchCovers" => "封面",
                    _ => c,
                })
                .collect::<Vec<_>>()
                .join(" / "),
            p.last_error
                .as_ref()
                .map(|e| format!(" · {e}"))
                .unwrap_or_default()
        );
        ui::row(
            p.name.clone(),
            Some(subtitle),
            div()
                .flex()
                .items_center()
                .gap_1()
                .when(p.subscription.is_some(), |d| {
                    d.child(
                        ui::icon_button(
                            ElementId::Name(format!("plugin-check-{i}").into()),
                            "refresh-cw",
                            "更新此来源",
                        )
                        .when(!self.plugin_busy, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.plugin_update_one(update_id.clone(), cx);
                            }))
                        })
                        .when(self.plugin_busy, |d| {
                            d.opacity(0.35).cursor_default().tooltip(|_, cx| {
                                cx.new(|_| {
                                    gpui_component::tooltip::Tooltip::new(
                                        "正在执行另一个插件更新操作",
                                    )
                                })
                                .into()
                            })
                        }),
                    )
                })
                .child(
                    ui::switch(
                        ElementId::Name(format!("plugin-enabled-{i}").into()),
                        p.enabled,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if change(|c| {
                            if let Some(p) = c.plugins.iter_mut().find(|p| p.id == toggle_id) {
                                p.enabled = !p.enabled;
                            }
                        })
                        .is_err()
                        {
                            this.settings_status = "保存失败".into();
                        }
                        cx.notify();
                    })),
                )
                .child(ui::icon("chevron-right", 16., crate::workspace::muted())),
        )
        .id(ElementId::Name(format!("plugin-row-{i}").into()))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.plugin_selected = Some(details_id.clone());
            this.plugin_interval.update(cx, |s, cx| {
                s.set_value(p.interval_hours.to_string(), window, cx)
            });
            this.plugin_subscription.update(cx, |s, cx| {
                s.set_value(p.subscription.clone().unwrap_or_default(), window, cx)
            });
            let config = super::config_for(&p);
            this.plugin_config.update(cx, |s, cx| {
                s.set_value(
                    serde_json::to_string_pretty(&config).unwrap_or_default(),
                    window,
                    cx,
                )
            });
            this.navigate_settings(SettingsPage::PluginDetails, cx);
        }))
    }

    pub(crate) fn render_plugin_group(&self, cx: &mut Context<Self>) -> Div {
        let key = self.plugin_selected_group.clone().unwrap_or_default();
        let plugins = super::summaries()
            .plugins
            .into_iter()
            .filter(|p| p.group_key() == key)
            .collect::<Vec<_>>();
        let Some(first) = plugins.first() else {
            return div().child("导入包已移除");
        };
        let ids = plugins.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let enabled = plugins.iter().all(|p| p.enabled);
        let auto = plugins
            .iter()
            .filter(|p| p.subscription.is_some())
            .all(|p| p.auto_update);
        let subscriptions = plugins.iter().any(|p| p.subscription.is_some());
        let enable_ids = ids.clone();
        let auto_ids = ids.clone();
        let update_ids = ids.clone();
        let remove_ids = ids.clone();
        let interval_ids = ids;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::workspace::heading(first.group_name()))
            .child(ui::group(
                Some("导入包"),
                vec![
                    ui::row(
                        "启用包内插件",
                        Some("各能力仍在标签、歌词等来源页独立设置".into()),
                        ui::switch("package-enabled", enabled).on_click(cx.listener(
                            move |_, _, _, cx| {
                                let _ = change(|c| {
                                    for p in &mut c.plugins {
                                        if enable_ids.contains(&p.id) {
                                            p.enabled = !enabled;
                                        }
                                    }
                                });
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
                    ui::row(
                        "检查更新",
                        Some(
                            if self.plugin_busy {
                                "插件更新正在进行中，完成后即可继续"
                            } else if subscriptions {
                                "从订阅更新此包内已安装的插件"
                            } else {
                                "本地包请重新导入新版文件"
                            }
                            .into(),
                        ),
                        ui::icon_button(
                            "package-update",
                            "refresh-cw",
                            if self.plugin_busy {
                                "正在执行其他插件更新操作"
                            } else if subscriptions {
                                "更新整个导入包"
                            } else {
                                "本地包请重新导入新版文件更新"
                            },
                        )
                        .when(!self.plugin_busy && subscriptions, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.plugin_update_ids(update_ids.clone(), cx)
                            }))
                        })
                        .when(self.plugin_busy || !subscriptions, |d| {
                            d.opacity(0.35).cursor_default()
                        }),
                    )
                    .into_any_element(),
                ],
            ))
            .when(subscriptions, |d| {
                d.child(ui::group(
                    Some("订阅策略"),
                    vec![
                        ui::row(
                            "自动检查更新",
                            None,
                            ui::switch("package-auto", auto).on_click(cx.listener(
                                move |_, _, _, cx| {
                                    let _ = change(|c| {
                                        for p in &mut c.plugins {
                                            if auto_ids.contains(&p.id) && p.subscription.is_some()
                                            {
                                                p.auto_update = !auto;
                                            }
                                        }
                                    });
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element(),
                        ui::row(
                            "更新间隔",
                            Some("小时 · 统一应用到此包内插件".into()),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(80.))
                                        .child(TextInput::new(&self.plugin_interval)),
                                )
                                .child(
                                    ui::icon_button("package-interval", "save", "保存更新间隔")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match this
                                                .plugin_interval
                                                .read(cx)
                                                .value()
                                                .parse::<u64>()
                                            {
                                                Ok(hours) if (1..=8760).contains(&hours) => {
                                                    this.settings_status = change(|c| {
                                                        for p in &mut c.plugins {
                                                            if interval_ids.contains(&p.id) {
                                                                p.interval_hours = hours;
                                                            }
                                                        }
                                                    })
                                                    .map(|_| "已保存更新间隔".into())
                                                    .unwrap_or_else(|e| super::diagnostic(&e));
                                                }
                                                _ => {
                                                    this.settings_status =
                                                        "更新间隔应为 1–8760 小时".into()
                                                }
                                            };
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                    ],
                ))
            })
            .child(ui::group(
                Some("包内插件"),
                plugins
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| self.render_plugin_row(i, p, cx).into_any_element())
                    .collect(),
            ))
            .child(ui::row(
                "卸载整个导入包",
                Some("移除包内插件及其保存的参数".into()),
                ui::icon_button("package-remove", "trash-2", "卸载整个导入包").on_click(
                    cx.listener(move |this, _, _, cx| {
                        match change(|c| c.plugins.retain(|p| !remove_ids.contains(&p.id))) {
                            Ok(()) => {
                                for id in &remove_ids {
                                    if let Ok(entry) = super::credential_entry(id) {
                                        let _ = entry.delete_credential();
                                    }
                                }
                                this.plugin_selected_group = None;
                                this.navigate_settings(SettingsPage::Plugins, cx);
                                this.settings_status = "已卸载导入包".into();
                            }
                            Err(e) => this.settings_status = super::diagnostic(&e),
                        };
                        cx.notify();
                    }),
                ),
            ))
    }
    pub(crate) fn render_plugin_details(&self, cx: &mut Context<Self>) -> Div {
        let Some(p) = super::summaries()
            .plugins
            .into_iter()
            .find(|p| Some(&p.id) == self.plugin_selected.as_ref())
        else {
            return div().child("来源已移除");
        };
        let id = p.id.clone();
        let auto = id.clone();
        let remove = id.clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::workspace::heading(p.name.clone()))
            .child(crate::workspace::label(format!("{} · {}", p.id, p.version)))
            .child(ui::group(
                Some("来源设置"),
                p.capabilities
                    .iter()
                    .enumerate()
                    .filter_map(|(i, cap)| {
                        let page = match cap.as_str() {
                            "musicUrl" => SettingsPage::DownloadSources,
                            "searchSongs" => SettingsPage::TagSources,
                            "getLyrics" => SettingsPage::LyricSources,
                            "searchCovers" => SettingsPage::CoverSources,
                            _ => return None,
                        };
                        Some(
                            ui::navigation_row(
                                [
                                    "plugin-policy-0",
                                    "plugin-policy-1",
                                    "plugin-policy-2",
                                    "plugin-policy-3",
                                ][i.min(3)],
                                page.title(),
                                Some("使用开关与优先级在来源列表统一管理".into()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.navigate_settings(page, cx);
                            }))
                            .into_any_element(),
                        )
                    })
                    .collect(),
            ))
            .when(p.subscription.is_some(), |d| {
                d.child(ui::group(
                    Some("订阅更新"),
                    vec![
                        ui::row(
                            "自动检查更新",
                            Some("按订阅地址获取插件更新".into()),
                            ui::switch("plugin-auto-update", p.auto_update).on_click(cx.listener(
                                move |_, _, _, cx| {
                                    let _ = change(|c| {
                                        if let Some(p) = c.plugins.iter_mut().find(|p| p.id == auto)
                                        {
                                            p.auto_update = !p.auto_update
                                        }
                                    });
                                    cx.notify()
                                },
                            )),
                        )
                        .into_any_element(),
                        ui::row(
                            "订阅地址",
                            None,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(360.))
                                        .child(TextInput::new(&self.plugin_subscription)),
                                )
                                .child(
                                    ui::icon_button(
                                        "plugin-subscription-save",
                                        "save",
                                        "保存订阅地址",
                                    )
                                    .on_click(cx.listener({
                                        let subscription_id = id.clone();
                                        move |this, _, _, cx| {
                                            let value = this
                                                .plugin_subscription
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_owned();
                                            let valid =
                                                reqwest::Url::parse(&value).is_ok_and(|url| {
                                                    matches!(url.scheme(), "http" | "https")
                                                });
                                            if !valid {
                                                this.settings_status =
                                                    "请输入有效的 HTTP(S) 订阅地址".into();
                                            } else {
                                                this.settings_status = change(|c| {
                                                    if let Some(plugin) = c
                                                        .plugins
                                                        .iter_mut()
                                                        .find(|p| p.id == subscription_id)
                                                    {
                                                        plugin.subscription = Some(value);
                                                    }
                                                })
                                                .map(|_| "订阅地址已更新".into())
                                                .unwrap_or_else(|e| super::diagnostic(&e));
                                            }
                                            cx.notify();
                                        }
                                    })),
                                ),
                        )
                        .into_any_element(),
                        ui::row(
                            "检查间隔（小时）",
                            Some("1–8760 小时；程序运行时检查".into()),
                            div()
                                .w(px(100.))
                                .child(TextInput::new(&self.plugin_interval)),
                        )
                        .into_any_element(),
                    ],
                ))
            })
            .child(ui::group(
                Some("来源参数"),
                vec![
                    div()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(crate::workspace::label(
                            "JSON 参数将保存在系统凭据库；字段定义由插件提供",
                        ))
                        .children(
                            p.manifest["configFields"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|f| {
                                    crate::workspace::label(format!(
                                        "{} · {}",
                                        f["key"].as_str().unwrap_or_default(),
                                        f["type"].as_str().unwrap_or("text")
                                    ))
                                }),
                        )
                        .child(TextInput::new(&self.plugin_config).h(px(160.)))
                        .into_any_element(),
                ],
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::icon_button("remove-plugin", "trash-2", "移除来源与已保存参数")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = change(|c| c.plugins.retain(|p| p.id != remove));
                                if let Ok(entry) = super::credential_entry(&remove) {
                                    let _ = entry.delete_credential();
                                }
                                this.navigate_settings(SettingsPage::Plugins, cx);
                                this.plugin_selected = None;
                                cx.notify()
                            })),
                    )
                    .child(
                        ui::button("save-plugin-settings", "保存设置").on_click(cx.listener(
                            move |this, _, _, cx| {
                                let result = (|| -> Result<()> {
                                    let config: Value = serde_json::from_str(
                                        this.plugin_config.read(cx).value().as_str(),
                                    )
                                    .context("参数必须是 JSON 对象")?;
                                    if !config.is_object() {
                                        bail!("参数必须是 JSON 对象")
                                    };
                                    let hours =
                                        this.plugin_interval.read(cx).value().parse::<u64>()?;
                                    if !(1..=8760).contains(&hours) {
                                        bail!("间隔应为 1–8760 小时")
                                    };
                                    super::credential_entry(&id)?
                                        .set_password(&config.to_string())?;
                                    change(|c| {
                                        if let Some(p) = c.plugins.iter_mut().find(|p| p.id == id) {
                                            p.interval_hours = hours
                                        }
                                    })?;
                                    Ok(())
                                })();
                                this.settings_status =
                                    result.map(|_| "已保存来源设置".into()).unwrap_or_else(|_| {
                                        "保存失败：请检查 JSON、更新间隔和系统凭据库".into()
                                    });
                                cx.notify()
                            },
                        )),
                    ),
            )
    }
}

impl MusicDesk {
    pub(crate) fn render_unified_sources(&self, cap: &'static str, cx: &mut Context<Self>) -> Div {
        let builtins: Vec<usize> = if cap == "musicUrl" {
            self.settings.download_sources.order().to_vec()
        } else if cap == "getLyrics" {
            self.settings
                .lyric_source_order
                .iter()
                .copied()
                .filter(|i| *i != 7)
                .collect()
        } else {
            self.settings
                .tag_source_order
                .iter()
                .copied()
                .filter(|i| cap != "searchCovers" || [0, 1, 2, 4, 5, 6, 7, 8].contains(i))
                .collect()
        };
        let order = super::source_order(cap, &builtins);
        let snapshot = super::summaries();
        let rows = order
            .iter()
            .enumerate()
            .map(|(position, key)| {
                let builtin = key
                    .strip_prefix("builtin:")
                    .and_then(|i| i.parse::<usize>().ok());
                let p = snapshot.plugins.iter().find(|p| p.id == *key);
                let name = builtin
                    .map(|i| {
                        if cap == "musicUrl" {
                            crate::search_order::SOURCE_NAMES[i]
                        } else {
                            crate::tag_sources::SOURCES[i]
                        }
                    })
                    .map(str::to_owned)
                    .or_else(|| p.map(|p| p.name.clone()))
                    .unwrap_or_default();
                let enabled = if let Some(i) = builtin {
                    match cap {
                        "musicUrl" => self.settings.download_sources.enabled(i),
                        "getLyrics" => self.settings.lyric_sources[i],
                        "searchCovers" => super::builtin_cover_enabled(i),
                        _ => self.settings.tag_sources[i],
                    }
                } else {
                    p.is_some_and(|p| p.supports(cap))
                };
                let subtitle = p
                    .map(|p| {
                        if p.enabled {
                            format!(
                                "{} · {} · {} · v{}",
                                p.group_name(),
                                p.name,
                                p.id,
                                p.version
                            )
                        } else {
                            format!("{} · {} · {} · 已停用", p.group_name(), p.name, p.id)
                        }
                    })
                    .unwrap_or_else(|| "内置来源".into());
                let up = order.clone();
                let down = order.clone();
                let toggle = key.clone();
                ui::row(
                    name,
                    Some(subtitle),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            ui::icon_button(
                                ElementId::Name(format!("source-{cap}-{key}-up").into()),
                                "arrow-up",
                                "提高优先级",
                            )
                            .when(position == 0, |d| d.opacity(0.25))
                            .when(position > 0, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    let mut order = up.clone();
                                    order.swap(position, position - 1);
                                    if change(|c| {
                                        c.source_orders.insert(cap.into(), order);
                                    })
                                    .is_err()
                                    {
                                        this.settings_status = "保存来源排序失败".into();
                                    }
                                    cx.notify();
                                }))
                            }),
                        )
                        .child(
                            ui::icon_button(
                                ElementId::Name(format!("source-{cap}-{key}-down").into()),
                                "arrow-down",
                                "降低优先级",
                            )
                            .when(position + 1 == order.len(), |d| d.opacity(0.25))
                            .when(position + 1 < order.len(), |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    let mut order = down.clone();
                                    order.swap(position, position + 1);
                                    if change(|c| {
                                        c.source_orders.insert(cap.into(), order);
                                    })
                                    .is_err()
                                    {
                                        this.settings_status = "保存来源排序失败".into();
                                    }
                                    cx.notify();
                                }))
                            }),
                        )
                        .child(
                            ui::switch(
                                ElementId::Name(format!("source-{cap}-{key}-on").into()),
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(i) = builtin {
                                        match cap {
                                            "musicUrl" => {
                                                this.toggle_source(i, cx);
                                                return;
                                            }
                                            "getLyrics" => {
                                                this.settings.lyric_sources[i] =
                                                    !this.settings.lyric_sources[i]
                                            }
                                            "searchCovers" => {
                                                let key = format!("searchCovers:{toggle}");
                                                if change(|c| {
                                                    if c.disabled_sources.contains(&key) {
                                                        c.disabled_sources.retain(|v| v != &key);
                                                    } else {
                                                        c.disabled_sources.push(key);
                                                    }
                                                })
                                                .is_err()
                                                {
                                                    this.settings_status = "保存失败".into();
                                                }
                                                cx.notify();
                                                return;
                                            }
                                            _ => {
                                                this.settings.tag_sources[i] =
                                                    !this.settings.tag_sources[i]
                                            }
                                        }
                                        this.persist_preferences(cx);
                                    } else {
                                        if change(|c| {
                                            if let Some(p) =
                                                c.plugins.iter_mut().find(|p| p.id == toggle)
                                            {
                                                p.toggle_source(cap);
                                            }
                                        })
                                        .is_err()
                                        {
                                            this.settings_status = "保存失败".into();
                                        }
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
                .into_any_element()
            })
            .collect();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::workspace::label(if cap == "getLyrics" {
                "优先歌词格式，其次按来源顺序选择"
            } else if cap == "musicUrl" {
                "搜索平台与下载插件；可独立选择使用哪些来源"
            } else {
                "匹配度优先；同等匹配度按来源顺序选择"
            }))
            .child(ui::group(Some("启用与排序"), rows))
    }
}

impl MusicDesk {
    fn plugin_update_one(&mut self, id: String, cx: &mut Context<Self>) {
        self.plugin_update_ids(vec![id], cx);
    }
    fn plugin_update_ids(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if self.plugin_busy {
            return;
        }
        self.plugin_busy = true;
        self.settings_status = "正在检查此来源更新…".into();
        let task = self.runtime.spawn(super::update_selected(ids.clone()));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.plugin_busy = false;
                let errors = super::summaries()
                    .plugins
                    .into_iter()
                    .filter(|p| ids.contains(&p.id))
                    .filter_map(|p| p.last_error.map(|e| format!("{}：{e}", p.name)))
                    .collect::<Vec<_>>();
                this.settings_status = if !errors.is_empty() {
                    errors.join("；")
                } else {
                    match result {
                        Ok(Ok(0)) => "已是最新版本".into(),
                        Ok(Ok(_)) => "来源已更新".into(),
                        _ => "更新失败，保留已安装版本".into(),
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
