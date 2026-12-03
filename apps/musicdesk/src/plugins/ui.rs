use super::change;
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
        let all_fields: Vec<_> = config_fields(&plugin.manifest).collect();
        let has_fields = !all_fields.is_empty();
        let mut general_rows: Vec<AnyElement> = Vec::new();
        let mut advanced_rows: Vec<AnyElement> = Vec::new();
        let mut adv_customized = 0usize;

        for (key, field) in all_fields {
            let Some(input) = self.plugin_field_inputs.get(key) else {
                continue;
            };
            let visible = self.plugin_secret_visible.contains(key);
            let toggle_key = key.to_owned();
            let title = config_field_title(key, field);
            let required = field["required"].as_bool().unwrap_or(false);
            let has_default = !field["defaultValue"].is_null()
                && !field["defaultValue"]
                    .as_str()
                    .is_some_and(|s| s.trim().is_empty());
            let is_advanced =
                field["advanced"].as_bool().unwrap_or(false) && (!required || has_default);
            if is_advanced {
                let current = input.read(cx).value();
                let default_text = config_field_text(&field["defaultValue"]);
                if current.as_str() != default_text {
                    adv_customized += 1;
                }
            }
            let row = div()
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
                        .child(div().flex_1().min_w_0().child(TextInput::new(input)))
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
                                        let masked =
                                            if this.plugin_secret_visible.remove(&toggle_key) {
                                                true
                                            } else {
                                                this.plugin_secret_visible
                                                    .insert(toggle_key.clone());
                                                false
                                            };
                                        if let Some(input) =
                                            this.plugin_field_inputs.get(&toggle_key)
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
                )
                .into_any_element();
            if is_advanced {
                advanced_rows.push(row);
            } else {
                general_rows.push(row);
            }
        }

        if has_fields {
            advanced_rows.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(crate::workspace::label(
                        "原始 JSON 配置（保存时合并表单与 JSON，以表单为准）",
                    ))
                    .child(TextInput::new(&self.plugin_config).h(px(150.)))
                    .into_any_element(),
            );
        }

        let adv_summary = if advanced_rows.len() > 1 {
            format!("{} 项高级参数与 JSON", advanced_rows.len() - 1)
        } else {
            "原始 JSON 配置".to_owned()
        };
        let adv_header = ui::advanced_toggle_row(
            SharedString::from(format!("plugin-raw-config:{}", plugin.id)),
            "高级配置",
            adv_summary,
            adv_customized,
            false,
            self.plugin_show_raw_json,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.plugin_show_raw_json = !this.plugin_show_raw_json;
            cx.notify();
        }));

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
                    .children(general_rows)
                    .when(has_fields, |d| {
                        d.child(ui::advanced_section(
                            adv_header,
                            self.plugin_show_raw_json,
                            advanced_rows,
                        ))
                    })
                    .when(!has_fields, |d| {
                        d.child(TextInput::new(&self.plugin_config).h(px(160.)))
                    })
                    .into_any_element(),
            ],
        )
    }

    pub(crate) fn render_plugin_row(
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
        let kind_hint = match p.kind {
            super::Kind::NativeRust => "原生插件 · ",
            super::Kind::HttpAdapter => "HTTP 协议 · ",
            _ => "",
        };
        let subtitle = format!(
            "{kind_hint}{renamed_hint}v{} · {}{platforms_hint}{}",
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

    pub(crate) fn render_plugin_details(&self, cx: &mut Context<Self>) -> Div {
        use crate::packages::{self, PluginSubscriptionChange};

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
        let shared_subscription = p
            .subscription
            .as_ref()
            .and_then(|_| packages::shared_plugin_subscription_owner(&id));
        let has_subscription = p.subscription.is_some() && shared_subscription.is_none();
        let auto = id.clone();
        let auto_update = p.auto_update;
        let remove = p.clone();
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
            .when(p.kind == super::Kind::NativeRust, |d| {
                let transport = p.manifest["transport"]
                    .as_str()
                    .unwrap_or("DynamicLibrary");
                let artifact = p.manifest["artifactPath"]
                    .as_str()
                    .unwrap_or("未记录路径");
                d.child(crate::workspace::label(format!(
                    "原生运行时：{transport} · {artifact}"
                )))
            })
            .when(p.kind == super::Kind::HttpAdapter, |d| {
                let test_plugin = p.clone();
                let first_cap = p
                    .capabilities
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "searchSongs".into());
                d.child(ui::group(
                    Some("HTTP 协议调试"),
                    vec![
                        ui::row(
                            "实时试跑端点",
                            Some(format!("以示例关键词测试 {first_cap} 端点并校验字段提取（敏感凭据自动脱敏）")),
                            ui::button("plugin-http-test", "测试连接").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let Ok(spec) = serde_json::from_value::<
                                        super::http_adapter::HttpAdapterSpec,
                                    >(
                                        test_plugin.manifest["httpAdapter"].clone(),
                                    ) else {
                                        this.settings_status = "无法解析 HTTP 协议配置".into();
                                        cx.notify();
                                        return;
                                    };
                                    let cfg = super::config_for(&test_plugin);
                                    let cap = first_cap.clone();
                                    this.settings_status = format!("正在测试 {cap} 端点…");
                                    cx.notify();
                                    let task = this.runtime.spawn(async move {
                                        super::test_http_adapter(
                                            spec,
                                            cap,
                                            "晴天".into(),
                                            cfg,
                                        )
                                        .await
                                    });
                                    cx.spawn(async move |this, cx| {
                                        let report = task.await;
                                        let _ = this.update(cx, |this, cx| {
                                            match report {
                                                Ok(rep) if rep.ok => {
                                                    this.settings_status = format!(
                                                        "测试通过 · HTTP {} · {} ms · 提取 {} 条记录（{}）",
                                                        rep.status.unwrap_or(200),
                                                        rep.elapsed_ms,
                                                        rep.extracted.len(),
                                                        rep.rendered_url
                                                    );
                                                }
                                                Ok(rep) => {
                                                    this.settings_status = format!(
                                                        "测试失败 · {}",
                                                        rep.error.unwrap_or_else(|| "未知错误".into())
                                                    );
                                                }
                                                Err(_) => {
                                                    this.settings_status =
                                                        "测试任务异常退出".into();
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                },
                            )),
                        )
                        .into_any_element(),
                    ],
                ))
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
            .when_some(shared_subscription, |d, package_id| {
                d.child(
                    ui::navigation_row(
                        "plugin-shared-subscription",
                        "扩展包订阅",
                        Some("在扩展包详情管理共享订阅".into()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_package_by_id(&package_id, window, cx);
                    })),
                )
            })
            .when(has_subscription, |d| {
                d.child(ui::group(
                    Some("订阅更新"),
                    vec![
                        ui::row(
                            "自动检查更新",
                            Some("按订阅地址获取插件更新".into()),
                            ui::switch("plugin-auto-update", p.auto_update).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings_status = packages::set_plugin_subscription(
                                        &auto,
                                        PluginSubscriptionChange::AutoUpdate(!auto_update),
                                    )
                                    .map(|_| "订阅更新策略已保存".into())
                                    .unwrap_or_else(|error| super::diagnostic(&error));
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
                                        move |this, _, window, cx| {
                                            ui::normalize_wrapped_single_line(
                                                &this.plugin_subscription,
                                                window,
                                                cx,
                                            );
                                            let value = this
                                                .plugin_subscription
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_owned();
                                            this.settings_status =
                                                packages::set_plugin_subscription(
                                                    &subscription_id,
                                                    PluginSubscriptionChange::Address(value),
                                                )
                                                .map(|_| "订阅地址已更新".into())
                                                .unwrap_or_else(|error| super::diagnostic(&error));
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
                                this.request_plugin_delete(&remove, cx);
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
                                    if let Some(hours) = hours {
                                        packages::set_plugin_subscription(
                                            &id,
                                            PluginSubscriptionChange::IntervalHours(hours),
                                        )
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
                            "软件不内置任何音乐搜索源，请前往「设置 → 扩展包」导入 LX 音源或外部插件",
                        ))
                        .child(
                            ui::button("go-plugins-from-sources", "前往扩展包管理").on_click(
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
