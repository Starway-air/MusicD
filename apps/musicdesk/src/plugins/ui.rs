use super::{change, import, import_confirmed, update_due};
use crate::ui;
use crate::{preferences::SettingsPage, *};
use anyhow::{Context as _, Result, bail};
use gpui::{prelude::*, *};
use gpui_component::input::TextInput;
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct SourceContextMenu {
    pub cap: &'static str,
    pub position: Point<Pixels>,
}

fn config_fields(manifest: &Value) -> impl Iterator<Item = (&str, &Value)> {
    manifest["configFields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|field| {
            let key = field["key"].as_str().filter(|key| !key.is_empty())?;
            Some((key, field))
        })
}

fn config_field_title<'a>(key: &'a str, field: &'a Value) -> &'a str {
    field["label"]
        .as_str()
        .or_else(|| field["name"].as_str())
        .unwrap_or(key)
}

fn config_field_secret(field: &Value) -> bool {
    field["type"] == "password" || field["secret"].as_bool().unwrap_or(false)
}

fn config_field_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

impl MusicDesk {
    pub(crate) fn load_plugin_config_inputs(
        &mut self,
        manifest: &Value,
        config: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugin_field_inputs = config_fields(manifest)
            .map(|(key, field)| {
                let secret = config_field_secret(field);
                let title = config_field_title(key, field).to_owned();
                let val = config_field_text(&config[key]);
                let input = if secret {
                    cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(title)
                            .masked(true)
                            .default_value(val)
                    })
                } else {
                    let entity = ui::wrapped_input(window, cx, 1, 3, title);
                    entity.update(cx, |state, cx| state.set_value(val, window, cx));
                    entity
                };
                (key.to_owned(), input)
            })
            .collect();
        self.plugin_secret_visible.clear();
        self.update_plugin_config_baseline(config, window, cx);
    }

    fn update_plugin_config_baseline(
        &mut self,
        config: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (key, input) in &self.plugin_field_inputs {
            input.update(cx, |input, cx| {
                input.set_value(config_field_text(&config[key]), window, cx);
            });
        }
        let raw = serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".into());
        self.plugin_config
            .update(cx, |input, cx| input.set_value(raw, window, cx));
        self.plugin_config_baseline = config;
    }

    fn collect_plugin_config(&self, manifest: &Value, cx: &Context<Self>) -> Result<Value> {
        let raw = self.plugin_config.read(cx).value();
        let mut config: Value = serde_json::from_str(&raw).map_err(|error| {
            anyhow::anyhow!(
                "高级 JSON 格式无效（第 {} 行，第 {} 列）",
                error.line(),
                error.column()
            )
        })?;
        let Some(values) = config.as_object_mut() else {
            bail!("高级 JSON 参数必须是对象");
        };
        for (key, field) in config_fields(manifest) {
            let baseline = &self.plugin_config_baseline[key];
            let title = config_field_title(key, field);
            if let Some(input) = self.plugin_field_inputs.get(key) {
                let text = input.read(cx).value();
                if text.as_str() != config_field_text(baseline) {
                    let field_type = field["type"].as_str().unwrap_or_default();
                    let value = if text.trim().is_empty() {
                        Value::String(String::new())
                    } else if config_field_secret(field) || matches!(field_type, "text" | "string")
                    {
                        Value::String(text.to_string())
                    } else if matches!(field_type, "number" | "integer") || baseline.is_number() {
                        let number: serde_json::Number = text
                            .trim()
                            .parse()
                            .with_context(|| format!("「{title}」必须是数字"))?;
                        if field_type == "integer" && !number.is_i64() && !number.is_u64() {
                            bail!("「{title}」必须是整数");
                        }
                        Value::Number(number)
                    } else if matches!(field_type, "boolean" | "checkbox") || baseline.is_boolean()
                    {
                        Value::Bool(
                            text.trim()
                                .parse()
                                .with_context(|| format!("「{title}」必须是 true 或 false"))?,
                        )
                    } else {
                        Value::String(text.to_string())
                    };
                    values.insert(key.to_owned(), value);
                }
            }
            if field["required"].as_bool().unwrap_or(false)
                && values.get(key).is_none_or(|value| {
                    value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty())
                })
            {
                bail!("请填写必填项「{title}」");
            }
            if config_field_secret(field)
                && values
                    .get(key)
                    .is_some_and(|value| !value.is_null() && !value.is_string())
            {
                bail!("「{title}」必须是文本");
            }
        }
        Ok(config)
    }

    fn render_plugin_config(&self, plugin: &super::Plugin, cx: &mut Context<Self>) -> Div {
        let has_fields = config_fields(&plugin.manifest).next().is_some();
        ui::group(
            Some("来源参数"),
            vec![
                div()
                    .p_3()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .relative()
                    .children(ui::layout_probe("plugin-config-form"))
                    .child(crate::workspace::label("参数保存在系统凭据库"))
                    .children(config_fields(&plugin.manifest).filter_map(|(key, field)| {
                        let input = self.plugin_field_inputs.get(key)?;
                        let visible = self.plugin_secret_visible.contains(key);
                        let toggle_key = key.to_owned();
                        let title = config_field_title(key, field);
                        let required = field["required"].as_bool().unwrap_or(false);
                        Some(
                            div()
                                .id(SharedString::from(format!(
                                    "plugin-field:{}:{key}",
                                    plugin.id
                                )))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(crate::workspace::label(if required {
                                    format!("{title} *")
                                } else {
                                    title.to_owned()
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div().flex_1().min_w_0().child(TextInput::new(input)),
                                        )
                                        .when(config_field_secret(field), |d| {
                                            d.child(
                                                ui::icon_button_active(
                                                    SharedString::from(format!(
                                                        "plugin-secret:{}:{key}",
                                                        plugin.id
                                                    )),
                                                    if visible { "eye-off" } else { "eye" },
                                                    if visible {
                                                        "隐藏明文"
                                                    } else {
                                                        "显示明文"
                                                    },
                                                    visible,
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        let masked = if this
                                                            .plugin_secret_visible
                                                            .remove(&toggle_key)
                                                        {
                                                            true
                                                        } else {
                                                            this.plugin_secret_visible
                                                                .insert(toggle_key.clone());
                                                            false
                                                        };
                                                        if let Some(input) = this
                                                            .plugin_field_inputs
                                                            .get(&toggle_key)
                                                        {
                                                            input.update(cx, |input, cx| {
                                                                input.set_masked(masked, window, cx)
                                                            });
                                                        }
                                                        cx.notify();
                                                    },
                                                )),
                                            )
                                        }),
                                ),
                        )
                    }))
                    .when(has_fields, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    ui::icon_button_active(
                                        SharedString::from(format!(
                                            "plugin-raw-config:{}",
                                            plugin.id
                                        )),
                                        if self.plugin_show_raw_json {
                                            "chevron-up"
                                        } else {
                                            "chevron-down"
                                        },
                                        if self.plugin_show_raw_json {
                                            "收起高级 JSON 编辑"
                                        } else {
                                            "展开高级 JSON 编辑"
                                        },
                                        self.plugin_show_raw_json,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.plugin_show_raw_json = !this.plugin_show_raw_json;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(crate::workspace::label("高级 JSON 配置")),
                        )
                    })
                    .when(!has_fields || self.plugin_show_raw_json, |d| {
                        d.when(has_fields, |d| {
                            d.child(crate::workspace::label(
                                "保存时合并表单与 JSON。同一参数在两处修改时，以表单为准。",
                            ))
                        })
                        .child(TextInput::new(&self.plugin_config).h(px(160.)))
                    })
                    .into_any_element(),
            ],
        )
    }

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
                    if this.plugin_busy {
                        this.settings_status = "正在处理其他插件任务，请稍候".into();
                        cx.notify();
                        return;
                    }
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
        let total_plugins = plugins.len();
        let search_plugins = plugins.iter().filter(|p| p.supports("musicUrl")).count();
        let meta_plugins = plugins
            .iter()
            .filter(|p| {
                p.supports("searchSongs") || p.supports("getLyrics") || p.supports("searchCovers")
            })
            .count();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .p(px(14.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .bg(ui::tokens::subtle())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!(
                                        "已安装 {total_plugins} 个插件 · 音乐搜索源 {search_plugins} 个 · 标签/歌词/封面源 {meta_plugins} 个"
                                    )),
                            )
                            .child(crate::workspace::label(if search_plugins == 0 {
                                "尚未启用搜索源；导入 LX 音源或外部插件后解锁搜索与下载"
                            } else {
                                "点击导入包可配置参数、子音源开关或重命名"
                            })),
                    ),
            )
            .child(ui::group(Some("导入来源"), vec![
                div()
                    .px(px(16.))
                    .py(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(crate::workspace::label("支持 LX .js、Lyrico ZIP 与订阅链接（导入后将运行脚本）"))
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
                        .child(
                            ui::icon_button_primary(
                                "plugin-import-url",
                                "download",
                                if self.plugin_busy {
                                    "正在处理导入…"
                                } else {
                                    "从上方地址或脚本导入 / 订阅"
                                },
                                !self.plugin_busy,
                            )
                            .when(!self.plugin_busy, |d| {
                                d.on_click(cx.listener(|this, _, _, cx| {
                                    this.plugin_import(
                                        this.plugin_input.read(cx).value().to_string(),
                                        cx,
                                    );
                                }))
                            }),
                        )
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
            .when(plugins.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .py(px(12.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .child(ui::empty_state(
                            "blocks",
                            "暂无来源插件",
                            "在上方粘贴脚本或订阅链接，或从本地导入 .js / .zip 插件",
                        )),
                )
            })
            .children({
                let unhealthy: Vec<_> = super::unhealthy_plugins(3)
                    .into_iter()
                    .filter(|h| !self.dismissed_plugin_warnings.contains(&h.health_key))
                    .collect();
                unhealthy.into_iter().enumerate().map(|(wi, health)| {
                    let pid = health.plugin_id.clone();
                    let sub_code = health.sub_source_code.clone();
                    let hkey = health.health_key.clone();
                    let pname = health.plugin_name.clone();
                    let dismiss_id = health.health_key.clone();
                    let disable_label = if health.sub_source_code.is_some() {
                        "禁用此子音源"
                    } else {
                        "立即禁用"
                    };
                    div()
                        .id(ElementId::Name(format!("plugin-list-unhealthy-{wi}").into()))
                        .w_full()
                        .p(px(12.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::danger())
                        .bg(theme_rgba(0xd8565614, 0xf0736f1c))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui::tokens::danger())
                                        .child(format!(
                                            "音源「{}」已连续失效 {} 次，建议禁用",
                                            health.plugin_name, health.consecutive_failures
                                        )),
                                )
                                .when(!health.last_error.is_empty(), |d| {
                                    d.child(crate::workspace::label(format!(
                                        "最近错误：{}",
                                        health.last_error
                                    )))
                                }),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    ui::icon_button_danger(
                                        ElementId::Name(format!("plugin-list-disable-{wi}").into()),
                                        "ban",
                                        disable_label,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.disable_unhealthy_plugin(
                                            pid.clone(),
                                            sub_code.clone(),
                                            hkey.clone(),
                                            pname.clone(),
                                            cx,
                                        );
                                    })),
                                )
                                .child(
                                    ui::icon_button(
                                        ElementId::Name(format!("plugin-list-dismiss-{wi}").into()),
                                        "x",
                                        "暂不提醒",
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismissed_plugin_warnings.insert(dismiss_id.clone());
                                        cx.notify();
                                    })),
                                ),
                        )
                })
            })
            .children({
                let mut groups = std::collections::BTreeMap::<String, Vec<super::Plugin>>::new();
                for p in plugins { groups.entry(p.group_key()).or_default().push(p); }
                groups.into_iter().enumerate().map(|(i, (key, rows))| {
                    let title = rows[0].group_name();
                    let capabilities = [ ("musicUrl", "下载"), ("searchSongs", "标签"), ("getLyrics", "歌词"), ("searchCovers", "封面") ].into_iter().filter(|(cap,_)| rows.iter().any(|p| p.capabilities.iter().any(|c| c == cap))).map(|(_,s)| s).collect::<Vec<_>>().join(" / ");
                    let errors = rows.iter().filter(|p| p.last_error.is_some()).count();
                    let editing = self.plugin_editing_package.as_deref() == Some(key.as_str());
                    if editing {
                        let save_key = key.clone();
                        div()
                            .id(ElementId::Name(format!("plugin-package-edit-{i}").into()))
                            .w_full()
                            .px(px(16.))
                            .py(px(12.))
                            .rounded(px(ui::metrics::RADIUS_CARD))
                            .border_1()
                            .border_color(ui::tokens::accent_line())
                            .bg(ui::tokens::raised())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(TextInput::new(&self.plugin_package_rename_input).min_h(px(32.))),
                            )
                            .child(
                                ui::icon_button_primary(
                                    ElementId::Name(format!("plugin-package-save-{i}").into()),
                                    "check",
                                    "保存包名称",
                                    true,
                                )
                                .size(px(32.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let next = this
                                        .plugin_package_rename_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_owned();
                                    match super::rename_package(&save_key, &next) {
                                        Ok(()) => {
                                            this.plugin_editing_package = None;
                                            this.settings_status = if next.is_empty() {
                                                "已恢复默认插件名称".into()
                                            } else {
                                                format!("已重命名为「{next}」")
                                            };
                                            this.show_toast(&this.settings_status.clone(), false, cx);
                                        }
                                        Err(err) => {
                                            this.settings_status = format!("重命名失败：{err:#}");
                                        }
                                    }
                                    cx.notify();
                                })),
                            )
                            .child(
                                ui::icon_button(
                                    ElementId::Name(format!("plugin-package-cancel-{i}").into()),
                                    "x",
                                    "取消重命名",
                                )
                                .size(px(32.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.plugin_editing_package = None;
                                    cx.notify();
                                })),
                            )
                            .into_any_element()
                    } else {
                        let edit_key = key.clone();
                        let edit_title = title.clone();
                        let nav_key = key.clone();
                        let nav_interval = rows[0].interval_hours.to_string();
                        ui::row(
                            title,
                            Some(format!(
                                "{} 个插件 · {}{}",
                                rows.len(),
                                capabilities,
                                if errors > 0 {
                                    format!(" · {errors} 项更新失败")
                                } else {
                                    String::new()
                                }
                            )),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    ui::icon_button(
                                        ElementId::Name(format!("plugin-package-rename-{i}").into()),
                                        "pencil",
                                        "重命名此插件/导入包",
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.plugin_editing_package = Some(edit_key.clone());
                                        this.plugin_package_rename_input.update(cx, |s, cx| {
                                            s.set_value(edit_title.clone(), window, cx);
                                        });
                                        cx.notify();
                                    })),
                                )
                                .child(ui::icon("chevron-right", 16., crate::workspace::muted())),
                        )
                        .id(ElementId::Name(format!("plugin-package-{i}").into()))
                        .cursor_pointer()
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .bg(ui::tokens::raised())
                        .hover(|s| s.bg(ui::tokens::subtle()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.plugin_selected_group = Some(nav_key.clone());
                            this.plugin_interval
                                .update(cx, |s, cx| s.set_value(nav_interval.clone(), window, cx));
                            this.plugin_package_rename_input.update(cx, |s, cx| {
                                s.set_value(rows[0].group_name(), window, cx);
                            });
                            this.navigate_settings(SettingsPage::PluginGroup, cx);
                        }))
                        .into_any_element()
                    }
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
        let display_name = p.display_name().to_owned();
        let renamed_hint = if p
            .custom_name
            .as_deref()
            .is_some_and(|n| !n.trim().is_empty() && n.trim() != p.name)
        {
            format!("原名：{} · ", p.name)
        } else {
            String::new()
        };
        let platforms_hint = if p.kind == super::Kind::Lx {
            let subs = p.declared_sub_sources();
            if subs.is_empty() {
                String::new()
            } else {
                let active = subs.iter().filter(|s| s.enabled).count();
                let names: Vec<String> = subs
                    .iter()
                    .map(|s| {
                        if s.enabled {
                            s.label.clone()
                        } else {
                            format!("{}(关)", s.label)
                        }
                    })
                    .collect();
                format!(" · {active}/{} 音源：{}", subs.len(), names.join("/"))
            }
        } else {
            String::new()
        };
        let subtitle = format!(
            "{renamed_hint}v{} · {}{platforms_hint}{}",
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
            display_name.clone(),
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
            this.plugin_rename
                .update(cx, |s, cx| s.set_value(display_name.clone(), window, cx));
            this.plugin_interval.update(cx, |s, cx| {
                s.set_value(p.interval_hours.to_string(), window, cx)
            });
            this.plugin_subscription.update(cx, |s, cx| {
                s.set_value(p.subscription.clone().unwrap_or_default(), window, cx)
            });
            this.load_plugin_config_inputs(&p.manifest, super::config_for(&p), window, cx);
            this.plugin_show_raw_json = config_fields(&p.manifest).next().is_none();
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
        let rename_group_key = key.clone();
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
                        "显示名称",
                        Some("自定义在插件列表中的显示名称（留空恢复默认）".into()),
                        div()
                            .w(px((self.workspace_width * 0.4).clamp(150., 300.)))
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w(px(85.)).child(
                                TextInput::new(&self.plugin_package_rename_input).h(px(30.)),
                            ))
                            .child(
                                ui::icon_button_primary(
                                    "package-rename-save",
                                    "check",
                                    "保存导入包名称",
                                    true,
                                )
                                .size(px(30.))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let next = this
                                            .plugin_package_rename_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_owned();
                                        match super::rename_package(&rename_group_key, &next) {
                                            Ok(()) => {
                                                this.settings_status = if next.is_empty() {
                                                    "已恢复默认导入包名称".into()
                                                } else {
                                                    format!("已重命名为「{next}」")
                                                };
                                                this.show_toast(
                                                    &this.settings_status.clone(),
                                                    false,
                                                    cx,
                                                );
                                            }
                                            Err(err) => {
                                                this.settings_status =
                                                    format!("重命名失败：{err:#}");
                                            }
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
                    ui::row(
                        "启用包内插件",
                        Some("能力开关与优先级请在各来源页配置".into()),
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
                                "正在执行其他更新任务"
                            } else if subscriptions {
                                "检查并更新包内订阅插件"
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
        let rename_id = id.clone();
        let reset_name_id = id.clone();
        let original_name = p.name.clone();
        let has_subscription = p.subscription.is_some();
        let auto = id.clone();
        let remove = id.clone();
        let sub_sources = p.declared_sub_sources();
        let lx_summary = if !sub_sources.is_empty() {
            let parts: Vec<String> = sub_sources
                .iter()
                .map(|sub| {
                    if sub.qualities.is_empty() {
                        sub.label.clone()
                    } else {
                        format!("{}（{}）", sub.label, sub.qualities.join("/"))
                    }
                })
                .collect();
            Some(parts.join(" · "))
        } else {
            None
        };
        let sub_source_rows: Vec<AnyElement> = if sub_sources.is_empty() {
            Vec::new()
        } else {
            let enabled_count = sub_sources.iter().filter(|s| s.enabled).count();
            let all_on = enabled_count == sub_sources.len();
            let bulk_id_on = id.clone();
            let bulk_id_off = id.clone();
            let mut rows = Vec::with_capacity(sub_sources.len() + 1);
            rows.push(
                ui::row(
                    format!("已开启 {enabled_count} / {} 条子音源", sub_sources.len()),
                    Some("可单独开启或关闭任意平台子音源，关闭后不参与搜索与解析".into()),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            ui::icon_button(
                                "plugin-subs-enable-all",
                                "list-checks",
                                "全部开启子音源",
                            )
                            .when(all_on, |d| d.opacity(0.4).cursor_default())
                            .when(!all_on, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    if change(|c| {
                                        if let Some(plugin) =
                                            c.plugins.iter_mut().find(|p| p.id == bulk_id_on)
                                        {
                                            plugin.set_all_sub_sources_enabled(true);
                                        }
                                    })
                                    .is_err()
                                    {
                                        this.settings_status = "保存子音源开关失败".into();
                                    }
                                    cx.notify();
                                }))
                            }),
                        )
                        .child(
                            ui::icon_button_danger(
                                "plugin-subs-disable-all",
                                "ban",
                                "全部关闭子音源",
                            )
                            .when(enabled_count == 0, |d| d.opacity(0.4).cursor_default())
                            .when(enabled_count > 0, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    if change(|c| {
                                        if let Some(plugin) =
                                            c.plugins.iter_mut().find(|p| p.id == bulk_id_off)
                                        {
                                            plugin.set_all_sub_sources_enabled(false);
                                        }
                                    })
                                    .is_err()
                                    {
                                        this.settings_status = "保存子音源开关失败".into();
                                    }
                                    cx.notify();
                                }))
                            }),
                        ),
                )
                .into_any_element(),
            );
            for sub in &sub_sources {
                let toggle_plugin_id = id.clone();
                let toggle_code = sub.code.clone();
                let cap_text = if sub.supports_search {
                    "搜索 / 解析"
                } else {
                    "目录搜索 / 解析"
                };
                let q_text = if sub.qualities.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", sub.qualities.join("/"))
                };
                let state_hint = if !p.enabled {
                    " · 插件总开关已关闭（开启子音源将自动启用）"
                } else {
                    ""
                };
                rows.push(
                    ui::row(
                        format!("{}（{}）", sub.label, sub.code),
                        Some(format!("{cap_text}{q_text}{state_hint}")),
                        ui::switch(
                            ElementId::Name(
                                format!("plugin-detail-sub:{}:{}", p.id, sub.code).into(),
                            ),
                            sub.enabled,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if change(|c| {
                                if let Some(plugin) =
                                    c.plugins.iter_mut().find(|p| p.id == toggle_plugin_id)
                                {
                                    plugin.toggle_sub_source(&toggle_code);
                                }
                            })
                            .is_err()
                            {
                                this.settings_status = "保存子音源开关失败".into();
                            }
                            cx.notify();
                        })),
                    )
                    .into_any_element(),
                );
            }
            rows
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::workspace::heading(p.display_name().to_owned()))
            .child(crate::workspace::label(format!(
                "原名：{} · ID：{} · v{}",
                p.name, p.id, p.version
            )))
            .when_some(lx_summary, |d, summary| {
                d.child(crate::workspace::label(format!(
                    "支持平台与音质：{summary}"
                )))
            })
            .child(ui::group(
                Some("插件名称"),
                vec![
                    ui::row(
                        "显示名称",
                        Some(
                            "自定义在搜索结果、来源排序与插件列表中显示的名称；插件更新时自动保留"
                                .into(),
                        ),
                        div()
                            .w(px((self.workspace_width * 0.45).clamp(170., 360.)))
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(82.))
                                    .child(TextInput::new(&self.plugin_rename)),
                            )
                            .child(
                                ui::icon_button_primary(
                                    "plugin-rename-save",
                                    "check",
                                    "保存插件显示名称",
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let next =
                                            this.plugin_rename.read(cx).value().trim().to_owned();
                                        this.settings_status =
                                            super::rename_plugin(&rename_id, &next)
                                                .map(|_| "插件显示名称已更新".into())
                                                .unwrap_or_else(|e| super::diagnostic(&e));
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                ui::icon_button(
                                    "plugin-rename-reset",
                                    "refresh-cw",
                                    "恢复插件原名",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.plugin_rename.update(cx, |s, cx| {
                                            s.set_value(original_name.clone(), window, cx)
                                        });
                                        this.settings_status =
                                            super::rename_plugin(&reset_name_id, "")
                                                .map(|_| "已恢复插件原名".into())
                                                .unwrap_or_else(|e| super::diagnostic(&e));
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
                ],
            ))
            .when(!sub_source_rows.is_empty(), |d| {
                d.child(ui::group(Some("子音源开关"), sub_source_rows))
            })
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
                                .w(px((self.workspace_width * 0.5).clamp(140., 340.)))
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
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
                                                        plugin.subscription = Some(
                                                            super::install::normalize_url(&value),
                                                        );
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
            .child(self.render_plugin_config(&p, cx))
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
                        ui::primary_button("save-plugin-settings", "save", "保存设置")
                            .relative()
                            .children(ui::layout_probe("plugin-config-save"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let result = (|| -> Result<Value> {
                                    let config = this.collect_plugin_config(&p.manifest, cx)?;
                                    let hours = if has_subscription {
                                        let hours = this
                                            .plugin_interval
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<u64>()
                                            .context("检查间隔应为 1–8760 小时的整数")?;
                                        if !(1..=8760).contains(&hours) {
                                            bail!("间隔应为 1–8760 小时")
                                        }
                                        Some(hours)
                                    } else {
                                        None
                                    };
                                    super::save_plugin_config(&id, &config)?;
                                    if let Some(hours) =
                                        hours.filter(|hours| *hours != p.interval_hours)
                                    {
                                        change(|c| {
                                            if let Some(p) =
                                                c.plugins.iter_mut().find(|p| p.id == id)
                                            {
                                                p.interval_hours = hours
                                            }
                                        })
                                        .context("来源参数已保存，更新间隔写入失败")?;
                                    }
                                    Ok(config)
                                })();
                                let (message, error) = match result {
                                    Ok(config) => {
                                        this.update_plugin_config_baseline(config, window, cx);
                                        ("已保存来源设置".to_owned(), false)
                                    }
                                    Err(error) => (format!("保存失败：{error:#}"), true),
                                };
                                this.settings_status = message.clone();
                                this.status = message.clone();
                                this.show_toast(&message, error, cx);
                                cx.notify()
                            })),
                    ),
            )
    }
}

impl MusicDesk {
    fn persist_source_order(
        &mut self,
        cap: &'static str,
        order: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if change(|c| {
            c.source_orders.insert(cap.into(), order);
        })
        .is_err()
        {
            self.settings_status = "保存来源排序失败".into();
        }
        cx.notify();
    }

    fn source_cap_builtins(&self, cap: &'static str) -> Vec<usize> {
        if cap == "musicUrl" {
            Vec::new()
        } else if cap == "getLyrics" {
            self.settings
                .lyric_sources
                .order()
                .iter()
                .copied()
                .filter(|i| *i != 7)
                .collect()
        } else {
            self.settings
                .tag_sources
                .order()
                .iter()
                .copied()
                .filter(|i| cap != "searchCovers" || [0, 1, 2, 4, 5, 6, 7, 8].contains(i))
                .collect()
        }
    }

    fn source_key_enabled(&self, cap: &'static str, snapshot: &super::Catalog, key: &str) -> bool {
        if let Some(i) = key
            .strip_prefix("builtin:")
            .and_then(|s| s.parse::<usize>().ok())
        {
            return match cap {
                "musicUrl" => self.settings.download_sources.enabled(i),
                "getLyrics" => self.settings.lyric_sources.enabled(i),
                "searchCovers" => super::builtin_cover_enabled(i),
                _ => self.settings.tag_sources.enabled(i),
            };
        }
        if let Some((pid, code)) = super::split_sub_source_key(key) {
            return snapshot
                .plugins
                .iter()
                .find(|p| p.id == pid)
                .is_some_and(|p| p.sub_source_enabled(code));
        }
        snapshot
            .plugins
            .iter()
            .find(|p| p.id == key)
            .is_some_and(|p| p.supports(cap))
    }

    fn set_sources_enabled(
        &mut self,
        cap: &'static str,
        keys: &[String],
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let mut settings_changed = false;
        let mut catalog_ops: Vec<String> = Vec::new();
        for key in keys {
            if let Some(i) = key
                .strip_prefix("builtin:")
                .and_then(|s| s.parse::<usize>().ok())
            {
                match cap {
                    "musicUrl" => {
                        self.settings.download_sources.set_enabled(i, enabled);
                        settings_changed = true;
                    }
                    "getLyrics" => {
                        self.settings.lyric_sources.set_enabled(i, enabled);
                        settings_changed = true;
                    }
                    "searchCovers" => {
                        catalog_ops.push(key.clone());
                    }
                    _ => {
                        self.settings.tag_sources.set_enabled(i, enabled);
                        settings_changed = true;
                    }
                }
            } else {
                catalog_ops.push(key.clone());
            }
        }
        if settings_changed && let Err(error) = settings::save_settings(&self.settings) {
            self.settings_status = format!("保存来源设置失败：{error}");
        }
        if !catalog_ops.is_empty()
            && change(|c| {
                for key in &catalog_ops {
                    if let Some(i) = key
                        .strip_prefix("builtin:")
                        .and_then(|s| s.parse::<usize>().ok())
                        && cap == "searchCovers"
                    {
                        let disabled_key = format!("searchCovers:builtin:{i}");
                        if enabled {
                            c.disabled_sources.retain(|v| v != &disabled_key);
                        } else if !c.disabled_sources.contains(&disabled_key) {
                            c.disabled_sources.push(disabled_key);
                        }
                    } else if let Some((pid, code)) = super::split_sub_source_key(key) {
                        if let Some(p) = c.plugins.iter_mut().find(|p| p.id == pid) {
                            p.set_sub_source_enabled(code, enabled);
                        }
                    } else if let Some(p) = c.plugins.iter_mut().find(|p| p.id == key.as_str()) {
                        p.set_source_enabled(cap, enabled);
                    }
                }
            })
            .is_err()
        {
            self.settings_status = "保存来源设置失败".into();
        }
        cx.notify();
    }

    pub(crate) fn render_source_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.page != Page::Settings {
            return None;
        }
        let state = self.source_context_menu.clone()?;
        let cap = state.cap;
        let builtins = self.source_cap_builtins(cap);
        let order = super::source_order(cap, &builtins);
        let snapshot = super::summaries();
        let selected_set = self.source_order_selected.get(cap);
        let targets: Vec<String> = order
            .iter()
            .filter(|key| selected_set.is_some_and(|set| set.contains(*key)))
            .cloned()
            .collect();
        if targets.is_empty() {
            return None;
        }
        let selected_count = targets.len();
        let multi = selected_count > 1;
        let can_pin_top = {
            let mut probe = order.clone();
            crate::ordering::move_selected_to_top(&mut probe, &targets)
        };
        let can_move_up = {
            let mut probe = order.clone();
            crate::ordering::move_selected_step(&mut probe, &targets, -1)
        };
        let can_move_down = {
            let mut probe = order.clone();
            crate::ordering::move_selected_step(&mut probe, &targets, 1)
        };
        let any_disabled = targets
            .iter()
            .any(|key| !self.source_key_enabled(cap, &snapshot, key));
        let any_enabled = targets
            .iter()
            .any(|key| self.source_key_enabled(cap, &snapshot, key));

        let menu_row = |id: &'static str, icon_name: &'static str, title: String, enabled: bool| {
            let fg = if enabled {
                ui::tokens::text()
            } else {
                ui::tokens::text_tertiary()
            };
            let icon_fg = if enabled {
                ui::tokens::text_secondary()
            } else {
                ui::tokens::text_tertiary()
            };
            div()
                .id(id)
                .mx(px(5.))
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(ui::metrics::RADIUS_CONTROL))
                .text_size(px(13.))
                .text_color(fg)
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(ui::tokens::inset()))
                })
                .when(!enabled, |d| d.opacity(0.45).cursor_default())
                .child(ui::icon(icon_name, 16., icon_fg))
                .child(title)
        };

        let mut menu_box = div()
            .id("source-ctx-menu")
            .relative()
            .w(px(220.))
            .py(px(6.))
            .rounded(px(ui::metrics::RADIUS_CARD))
            .border_1()
            .border_color(ui::tokens::border())
            .bg(ui::tokens::raised())
            .shadow_lg()
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.source_context_menu = None;
                cx.notify();
            }));

        if multi {
            menu_box = menu_box
                .child(
                    div()
                        .px(px(13.))
                        .py(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui::tokens::text_tertiary())
                        .child(format!("已选中 {selected_count} 个来源")),
                )
                .child(
                    div()
                        .mx(px(13.))
                        .my(px(4.))
                        .h(px(1.))
                        .bg(ui::tokens::border_soft()),
                );
        }

        let pin_order = order.clone();
        let pin_targets = targets.clone();
        let up_order = order.clone();
        let up_targets = targets.clone();
        let down_order = order.clone();
        let down_targets = targets.clone();
        let enable_targets = targets.clone();
        let disable_targets = targets;

        menu_box = menu_box
            .child(
                menu_row(
                    "source-ctx-pin-top",
                    "list-start",
                    if multi {
                        format!("批量置顶（{selected_count} 个）")
                    } else {
                        "置顶".into()
                    },
                    can_pin_top,
                )
                .when(can_pin_top, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.source_context_menu = None;
                        let mut next = pin_order.clone();
                        if crate::ordering::move_selected_to_top(&mut next, &pin_targets) {
                            this.persist_source_order(cap, next, cx);
                        } else {
                            cx.notify();
                        }
                    }))
                }),
            )
            .child(
                menu_row(
                    "source-ctx-move-up",
                    "arrow-up",
                    if multi {
                        "上移选中项".into()
                    } else {
                        "上移".into()
                    },
                    can_move_up,
                )
                .when(can_move_up, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.source_context_menu = None;
                        let mut next = up_order.clone();
                        if crate::ordering::move_selected_step(&mut next, &up_targets, -1) {
                            this.persist_source_order(cap, next, cx);
                        } else {
                            cx.notify();
                        }
                    }))
                }),
            )
            .child(
                menu_row(
                    "source-ctx-move-down",
                    "arrow-down",
                    if multi {
                        "下移选中项".into()
                    } else {
                        "下移".into()
                    },
                    can_move_down,
                )
                .when(can_move_down, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.source_context_menu = None;
                        let mut next = down_order.clone();
                        if crate::ordering::move_selected_step(&mut next, &down_targets, 1) {
                            this.persist_source_order(cap, next, cx);
                        } else {
                            cx.notify();
                        }
                    }))
                }),
            );

        if any_disabled || any_enabled {
            menu_box = menu_box.child(
                div()
                    .mx(px(13.))
                    .my(px(4.))
                    .h(px(1.))
                    .bg(ui::tokens::border_soft()),
            );
        }
        if any_disabled {
            menu_box = menu_box.child(
                menu_row(
                    "source-ctx-enable",
                    "check",
                    if multi {
                        format!("批量启用（{selected_count} 个）")
                    } else {
                        "启用".into()
                    },
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.source_context_menu = None;
                    this.set_sources_enabled(cap, &enable_targets, true, cx);
                })),
            );
        }
        if any_enabled {
            menu_box = menu_box.child(
                menu_row(
                    "source-ctx-disable",
                    "ban",
                    if multi {
                        format!("批量关闭（{selected_count} 个）")
                    } else {
                        "关闭".into()
                    },
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.source_context_menu = None;
                    this.set_sources_enabled(cap, &disable_targets, false, cx);
                })),
            );
        }
        if multi {
            menu_box = menu_box
                .child(
                    div()
                        .mx(px(13.))
                        .my(px(4.))
                        .h(px(1.))
                        .bg(ui::tokens::border_soft()),
                )
                .child(
                    menu_row("source-ctx-clear", "x", "取消选中".into(), true).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.source_context_menu = None;
                            this.source_order_selected.remove(cap);
                            this.source_order_anchor.remove(cap);
                            cx.notify();
                        }),
                    ),
                );
        }

        Some(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(state.position)
                    .snap_to_window_with_margin(px(12.))
                    .child(ui::fade_panel(
                        "source-ctx-menu-anim",
                        self.anim.popover_seq,
                        menu_box,
                    )),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    pub(crate) fn select_all_sources_for_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use gpui::Focusable;
        let cap = match page {
            SettingsPage::DownloadSources => "musicUrl",
            SettingsPage::TagSources => "searchSongs",
            SettingsPage::LyricSources => "getLyrics",
            SettingsPage::CoverSources => "searchCovers",
            _ => return false,
        };
        if cap == "getLyrics"
            && self
                .lrcshare_input
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            return false;
        }
        let builtins = self.source_cap_builtins(cap);
        let order = super::source_order(cap, &builtins);
        let selected = self.source_order_selected.entry(cap).or_default();
        *selected = order.iter().cloned().collect();
        if let Some(first) = order.first() {
            self.source_order_anchor.insert(cap, first.clone());
        } else {
            self.source_order_anchor.remove(cap);
        }
        self.source_context_menu = None;
        cx.notify();
        true
    }

    pub(crate) fn render_unified_sources(&self, cap: &'static str, cx: &mut Context<Self>) -> Div {
        let builtins = self.source_cap_builtins(cap);
        let order = super::source_order(cap, &builtins);
        let snapshot = super::summaries();
        let selected_set = self.source_order_selected.get(cap);
        let ordered_keys = order.clone();
        let rows: Vec<AnyElement> = order
            .iter()
            .enumerate()
            .map(|(position, key)| {
                let builtin = key
                    .strip_prefix("builtin:")
                    .and_then(|i| i.parse::<usize>().ok());
                let sub_parts = super::split_sub_source_key(key);
                let plugin_id_ref = sub_parts.map_or(key.as_str(), |(pid, _)| pid);
                let p = snapshot.plugins.iter().find(|p| p.id == plugin_id_ref);
                let sub_info = sub_parts.and_then(|(_, code)| {
                    p.and_then(|plugin| {
                        plugin
                            .declared_sub_sources()
                            .into_iter()
                            .find(|sub| sub.code.eq_ignore_ascii_case(code))
                    })
                });
                let name = builtin
                    .map(|i| {
                        if cap == "musicUrl" {
                            crate::search_order::SOURCE_NAMES[i]
                        } else {
                            crate::tag_sources::SOURCES[i]
                        }
                    })
                    .map(str::to_owned)
                    .or_else(|| {
                        p.map(|p| {
                            if let Some(sub) = &sub_info {
                                format!("{} · {}", p.display_name(), sub.label)
                            } else if let Some((_, code)) = sub_parts {
                                format!(
                                    "{} · {}",
                                    p.display_name(),
                                    super::sub_source_label(code, None)
                                )
                            } else {
                                p.display_name().to_owned()
                            }
                        })
                    })
                    .unwrap_or_default();
                let enabled = if let Some(i) = builtin {
                    match cap {
                        "musicUrl" => self.settings.download_sources.enabled(i),
                        "getLyrics" => self.settings.lyric_sources.enabled(i),
                        "searchCovers" => super::builtin_cover_enabled(i),
                        _ => self.settings.tag_sources.enabled(i),
                    }
                } else if let Some((_, code)) = sub_parts {
                    p.is_some_and(|p| p.sub_source_enabled(code))
                } else {
                    p.is_some_and(|p| p.supports(cap))
                };
                let subtitle = p
                    .map(|p| {
                        if let Some((_, code)) = sub_parts {
                            let q_part = sub_info
                                .as_ref()
                                .filter(|sub| !sub.qualities.is_empty())
                                .map(|sub| format!(" · {}", sub.qualities.join("/")))
                                .unwrap_or_default();
                            if p.enabled {
                                format!("{} · 代码 {code}{q_part} · v{}", p.group_name(), p.version)
                            } else {
                                format!("{} · 代码 {code} · 插件已停用", p.group_name())
                            }
                        } else if p.enabled {
                            format!(
                                "{} · {} · {} · v{}",
                                p.group_name(),
                                p.display_name(),
                                p.id,
                                p.version
                            )
                        } else {
                            format!(
                                "{} · {} · {} · 已停用",
                                p.group_name(),
                                p.display_name(),
                                p.id
                            )
                        }
                    })
                    .unwrap_or_else(|| "内置来源".into());
                let is_selected = selected_set.is_some_and(|set| set.contains(key));
                let click_key = key.clone();
                let right_key = key.clone();
                let click_keys = ordered_keys.clone();
                let drag_key = key.clone();
                let drag_label: SharedString = format!("#{} {}", position + 1, name).into();
                let drop_target = key.clone();
                let drop_order = order.clone();
                let up = order.clone();
                let down = order.clone();
                let toggle = key.clone();
                let controls = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        ui::icon_button(
                            ElementId::Name(format!("source-{cap}-{key}-up").into()),
                            "arrow-up",
                            "提高优先级",
                        )
                        .when(position == 0, |d| d.opacity(0.25).cursor_default())
                        .when(position > 0, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                let mut next = up.clone();
                                next.swap(position, position - 1);
                                this.persist_source_order(cap, next, cx);
                            }))
                        }),
                    )
                    .child(
                        ui::icon_button(
                            ElementId::Name(format!("source-{cap}-{key}-down").into()),
                            "arrow-down",
                            "降低优先级",
                        )
                        .when(position + 1 == order.len(), |d| {
                            d.opacity(0.25).cursor_default()
                        })
                        .when(position + 1 < order.len(), |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                let mut next = down.clone();
                                next.swap(position, position + 1);
                                this.persist_source_order(cap, next, cx);
                            }))
                        }),
                    )
                    .child(
                        div().pl(px(4.)).child(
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
                                            "getLyrics" => this.settings.lyric_sources.toggle(i),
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
                                            _ => this.settings.tag_sources.toggle(i),
                                        }
                                        this.persist_preferences(cx);
                                    } else if let Some((pid, code)) =
                                        super::split_sub_source_key(&toggle)
                                    {
                                        let pid = pid.to_owned();
                                        let code = code.to_owned();
                                        if change(|c| {
                                            if let Some(p) =
                                                c.plugins.iter_mut().find(|p| p.id == pid)
                                            {
                                                p.toggle_sub_source(&code);
                                            }
                                        })
                                        .is_err()
                                        {
                                            this.settings_status = "保存失败".into();
                                        }
                                        cx.notify();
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
                    );
                div()
                    .id(ElementId::Name(format!("source-row-{cap}-{key}").into()))
                    .w_full()
                    .min_w_0()
                    .min_h(px(54.))
                    .px(px(12.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_t_2()
                    .border_color(gpui::transparent_black())
                    .when(is_selected, |d| d.bg(ui::tokens::accent_soft()))
                    .hover(|d| {
                        d.bg(if is_selected {
                            ui::tokens::accent_soft()
                        } else {
                            ui::tokens::subtle()
                        })
                    })
                    .cursor(CursorStyle::OpenHand)
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(ui::icon("grip", 13., ui::tokens::text_tertiary()))
                            .child(
                                div()
                                    .min_w(px(24.))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::tokens::text_tertiary())
                                    .child(format!("#{}", position + 1)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(19.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(16.))
                                    .text_color(ui::tokens::text_secondary())
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(controls)
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.source_context_menu = None;
                        let range = event.modifiers().shift;
                        let multi = event.modifiers().control || event.modifiers().platform;
                        let selected = this.source_order_selected.entry(cap).or_default();
                        let mut anchor = this.source_order_anchor.get(cap).cloned();
                        crate::ordering::apply_list_click(
                            selected,
                            &mut anchor,
                            &click_keys,
                            &click_key,
                            range,
                            multi,
                        );
                        if let Some(a) = anchor {
                            this.source_order_anchor.insert(cap, a);
                        } else {
                            this.source_order_anchor.remove(cap);
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let selected = this.source_order_selected.entry(cap).or_default();
                            if !selected.contains(&right_key) {
                                selected.clear();
                                selected.insert(right_key.clone());
                                this.source_order_anchor.insert(cap, right_key.clone());
                            }
                            this.source_context_menu = Some(SourceContextMenu {
                                cap,
                                position: event.position,
                            });
                            this.anim.popover_seq = this.anim.popover_seq.wrapping_add(1);
                            cx.notify();
                        }),
                    )
                    .on_drag(
                        ui::OrderDragItem {
                            scope: cap,
                            key: drag_key,
                        },
                        move |_, _, _, cx| cx.new(|_| ui::OrderDragPreview(drag_label.clone())),
                    )
                    .drag_over::<ui::OrderDragItem>(|row, _, _, _| {
                        row.border_t_2()
                            .border_color(ui::tokens::accent())
                            .bg(ui::tokens::accent_soft())
                    })
                    .on_drop(cx.listener(move |this, drag: &ui::OrderDragItem, _, cx| {
                        if drag.scope == cap {
                            cx.stop_propagation();
                            let mut next = drop_order.clone();
                            if crate::ordering::reorder_by_key(
                                &mut next,
                                &drag.key,
                                &drop_target,
                                false,
                            ) {
                                this.persist_source_order(cap, next, cx);
                            }
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let tail_order = order.clone();
        let row_count = rows.len();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(crate::workspace::label(if cap == "getLyrics" {
                "优先歌词格式，其次按来源顺序 · 支持拖拽、Ctrl/Shift/Ctrl+A 多选与右键菜单"
            } else if cap == "musicUrl" {
                "拖拽调整优先级 · 支持 Ctrl/Shift/Ctrl+A 多选后右键置顶、批量启停"
            } else {
                "匹配度优先，同分按来源顺序 · 支持拖拽、Ctrl/Shift/Ctrl+A 多选与右键菜单"
            }))
            .when(rows.is_empty() && cap == "musicUrl", |d| {
                d.child(
                    div()
                        .w_full()
                        .p(px(16.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .child(ui::empty_state(
                            "plug",
                            "尚未导入音乐搜索插件",
                            "软件不内置任何音乐搜索源，请前往「插件」页面导入 LX 音源或外部插件",
                        ))
                        .child(
                            ui::button("go-plugins-from-sources", "前往插件管理").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.navigate_settings(SettingsPage::Plugins, cx);
                                }),
                            ),
                        ),
                )
            })
            .when(!rows.is_empty() || cap != "musicUrl", |d| {
                d.child(ui::group(Some("启用与排序"), rows))
                    .when(row_count >= 2, |d| {
                        d.child(ui::reorder_tail_drop_zone(
                            ElementId::Name(format!("source-tail-{cap}").into()),
                            cx.listener(move |this, drag: &ui::OrderDragItem, _, cx| {
                                if drag.scope == cap {
                                    cx.stop_propagation();
                                    let mut next = tail_order.clone();
                                    if crate::ordering::reorder_to_end(&mut next, &drag.key) {
                                        this.persist_source_order(cap, next, cx);
                                    }
                                }
                            }),
                        ))
                    })
            })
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
