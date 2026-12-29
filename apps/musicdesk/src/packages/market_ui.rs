use super::{
    ImportOptions,
    market::{self, InstallStatus, Inventory, MarketIndex, MarketPlugin, Origin},
};
use crate::{
    MusicDesk, Page, WrappedInputState, overlays::Overlay, preferences::SettingsPage, settings,
    task::TaskScope, ui, workspace::label,
};
use gpui::{prelude::*, *};
use gpui_component::popup_menu::{PopupMenuExt, PopupMenuItem};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

const PER_PAGE: usize = 10;

struct Transfer {
    id: String,
    received: u64,
    handle: tokio::task::AbortHandle,
}

pub(crate) struct MarketUi {
    pub search: Entity<WrappedInputState>,
    pub address: Entity<WrappedInputState>,
    pub page: usize,
    pub active: bool,
    pub index: Option<MarketIndex>,
    pub origin: Origin,
    pub editing: bool,
    category: Option<String>,
    expanded: Option<String>,
    refreshing: bool,
    notice: Option<String>,
    error: Option<String>,
    refresh_scope: TaskScope,
    install_scope: TaskScope,
    transfer: Option<Transfer>,
}

impl MarketUi {
    pub fn new(window: &mut Window, cx: &mut App, settings: &settings::AppSettings) -> Self {
        let address =
            ui::wrapped_input(window, cx, 1, 4, "留空使用默认市场，或填写 HTTPS 索引地址");
        if let Some(value) = &settings.plugin_market_url {
            address.update(cx, |s, cx| s.set_value(value.clone(), window, cx));
        }
        Self {
            search: ui::wrapped_input(window, cx, 1, 2, "搜索插件、作者或标签"),
            address,
            page: 0,
            active: false,
            index: None,
            origin: Origin::Snapshot,
            editing: false,
            category: None,
            expanded: None,
            refreshing: false,
            notice: None,
            error: None,
            refresh_scope: TaskScope::default(),
            install_scope: TaskScope::default(),
            transfer: None,
        }
    }

    pub fn cancel_download(&mut self) {
        self.install_scope.cancel();
        if let Some(transfer) = self.transfer.take() {
            transfer.handle.abort();
        }
    }

    fn set_catalog(&mut self, index: MarketIndex, origin: Origin) {
        if let Some(category) = &self.category
            && !index.plugins.iter().any(|e| &e.category == category)
        {
            self.category = None;
        }
        self.index = Some(index);
        self.origin = origin;
        self.page = 0;
    }
}

impl MusicDesk {
    fn switch_market(&mut self, active: bool, cx: &mut Context<Self>) {
        self.market.active = active;
        self.settings_status.clear();
        self.scrollers.settings_form.reset_scroll();
        if !active {
            self.market.cancel_download();
        } else if self.market.index.is_none() && !self.market.refreshing {
            self.refresh_market(cx);
        }
        cx.notify();
    }

    fn save_market_source(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.market.address.read(cx).value().to_string();
        let next = if reset || raw.trim().is_empty() {
            None
        } else {
            match market::https_url(&raw) {
                Ok(url) => (url.as_str() != market::DEFAULT_INDEX).then(|| url.to_string()),
                Err(error) => {
                    self.market.error = Some(error.to_string());
                    cx.notify();
                    return;
                }
            }
        };
        if next != self.settings.plugin_market_url {
            self.market.cancel_download();
            self.market.refresh_scope.cancel();
            self.market.index = None;
            self.market.category = None;
            self.market.expanded = None;
            self.market
                .search
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.settings.plugin_market_url = next.clone();
            self.persist_view_preferences(cx);
        }
        self.market.address.update(cx, |s, cx| {
            s.set_value(next.unwrap_or_default(), window, cx)
        });
        self.market.editing = false;
        self.refresh_market(cx);
    }

    fn refresh_market(&mut self, cx: &mut Context<Self>) {
        if self.market.transfer.is_some() {
            return;
        }
        let source = self
            .settings
            .plugin_market_url
            .clone()
            .unwrap_or_else(|| market::DEFAULT_INDEX.into());
        let (ticket, _) = self.market.refresh_scope.begin();
        self.market.refreshing = true;
        self.market.notice = None;
        self.market.error = None;
        let needs_cache = self.market.index.is_none();
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            if needs_cache {
                let key = source.clone();
                let cached = runtime.spawn_blocking(move || market::snapshot(&key)).await;
                let keep = this
                    .update(cx, |this, cx| {
                        if !this.market.refresh_scope.is_current(ticket) {
                            return false;
                        }
                        if let Ok(Some((index, origin))) = cached {
                            this.market.set_catalog(index, origin);
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }
            let result = runtime
                .spawn(market::refresh(source))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let market = &mut this.market;
                if !market.refresh_scope.is_current(ticket) {
                    return;
                }
                market.refreshing = false;
                match result {
                    Ok((index, warning)) => {
                        market.set_catalog(index, Origin::Online);
                        market.notice = warning;
                    }
                    Err(error) => {
                        let missing = error
                            .downcast_ref::<reqwest::Error>()
                            .and_then(reqwest::Error::status)
                            == Some(reqwest::StatusCode::NOT_FOUND);
                        if missing && market.origin == Origin::Snapshot && market.index.is_some() {
                            market.notice =
                                Some("在线目录尚未发布，正在使用随版本提供的目录。".into());
                        } else {
                            if market.origin == Origin::Online {
                                market.origin = Origin::Cache;
                            }
                            market.notice =
                                Some(format!("刷新失败，可重试或更换市场地址。{error:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn prepare_market_install(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.market.transfer.is_some()
            || self.package_import_busy
            || self.overlays.top().is_some()
        {
            return;
        }
        let Some(entry) = self
            .market
            .index
            .as_ref()
            .and_then(|idx| idx.plugins.iter().find(|p| p.id == id))
            .cloned()
        else {
            return;
        };
        // Keep the exact version and hash shown when the user clicked. A
        // refresh completing later must not replace the active transfer.
        self.market.refresh_scope.cancel();
        self.market.refreshing = false;
        let (ticket, _) = self.market.install_scope.begin();
        self.market.error = None;
        let current = &self.workbench_state;
        let generation = current.generation;
        // A package preview needs action history and flows, not thousands of
        // unrelated audio paths or the user's last run parameters.
        let workbench = crate::workbench::WorkbenchState {
            workflows: current.workflows.clone(),
            custom_actions: current.custom_actions.clone(),
            action_history: current.action_history.clone(),
            generation,
            ..Default::default()
        };
        let size = entry.size;
        let (tx, mut rx) = tokio::sync::watch::channel(0);
        let task = self.runtime.spawn(async move {
            market::prepare(entry, workbench, |bytes| {
                let _ = tx.send(bytes);
            })
            .await
        });
        self.market.transfer = Some(Transfer {
            id: id.to_owned(),
            received: 0,
            handle: task.abort_handle(),
        });
        cx.spawn(async move |this, cx| {
            let mut tick = Instant::now();
            while rx.changed().await.is_ok() {
                let received = *rx.borrow_and_update();
                if received != size && tick.elapsed() < Duration::from_millis(80) {
                    continue;
                }
                tick = Instant::now();
                let _ = this.update(cx, |this, cx| {
                    if this.market.install_scope.is_current(ticket)
                        && let Some(current) = &mut this.market.transfer
                    {
                        current.received = received;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                if !this.market.install_scope.is_current(ticket) {
                    return;
                }
                this.market.transfer = None;
                if this.page != Page::Settings
                    || this.settings_page != SettingsPage::Plugins
                    || !this.market.active
                    || this.overlays.top().is_some()
                    || this.package_import_busy
                {
                    cx.notify();
                    return;
                }
                if generation != this.workbench_state.generation {
                    this.market.error = Some("工作台内容已变化，请重新检查扩展包。".into());
                    cx.notify();
                    return;
                }
                match result {
                    Ok(preview) => {
                        this.package_ui.clear_import_stage();
                        this.package_ui
                            .import_options
                            .push(ImportOptions::default_from_preview(&preview));
                        this.package_ui.import_previews.push(preview);
                        this.open_overlay(Overlay::UnifiedImport, cx);
                    }
                    Err(error) => {
                        let detail = format!("无法安装：{error:#}");
                        this.market.error = Some(detail.clone());
                        this.show_toast(&detail, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_extension_settings(&self, cx: &mut Context<Self>) -> Div {
        let active = self.market.active;
        let busy = self.market.refreshing || self.market.transfer.is_some();
        let tabs = ui::control_track()
            .children(ui::layout_probe("market-view-tabs"))
            .child(
                ui::track_segment("market-installed", "已安装", !active)
                    .relative()
                    .children(ui::layout_probe("market-installed"))
                    .on_click(cx.listener(|this, _, _, cx| this.switch_market(false, cx))),
            )
            .child(
                ui::track_segment("market-browse", "插件市场", active)
                    .relative()
                    .children(ui::layout_probe("market-browse"))
                    .on_click(cx.listener(|this, _, _, cx| this.switch_market(true, cx))),
            );
        let bar = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(tabs)
            .when(active, |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            ui::icon_button("market-refresh", "refresh-cw", "刷新市场目录")
                                .size(px(ui::metrics::CONTROL_H))
                                .children(ui::layout_probe("market-refresh"))
                                .when(!busy, |d| {
                                    d.on_click(
                                        cx.listener(|this, _, _, cx| this.refresh_market(cx)),
                                    )
                                })
                                .when(busy, |d| d.opacity(0.4).cursor_default()),
                        )
                        .child(
                            ui::icon_button_active(
                                "market-options",
                                "settings-2",
                                "市场地址",
                                self.market.editing,
                            )
                            .size(px(ui::metrics::CONTROL_H))
                            .children(ui::layout_probe("market-options"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.market.editing = !this.market.editing;
                                cx.notify();
                            })),
                        ),
                )
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(bar)
            .child(if active {
                self.market_content(cx)
            } else {
                self.render_packages_page(cx)
            })
    }

    fn market_content(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.market;
        let mut body = div().w_full().min_w_0().flex().flex_col().gap(px(12.));
        if state.editing {
            body = body.child(
                ui::components::card_surface()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("市场索引地址 · 仅支持 HTTPS"))
                    .child(ui::form_input(&state.address).w_full().min_w_0())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .child(ui::button("market-reset", "恢复默认").on_click(
                                cx.listener(|this, _, w, cx| this.save_market_source(true, w, cx)),
                            ))
                            .child(
                                ui::primary_button("market-apply", "check", "保存并刷新").on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.save_market_source(false, w, cx)
                                    }),
                                ),
                            ),
                    ),
            );
        }
        if let Some(message) = &state.error {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(ui::tokens::danger())
                    .child(message.clone()),
            );
        }
        if let Some(notice) = &state.notice {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(ui::icon("info", 14., ui::tokens::text_secondary()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(ui::tokens::text_secondary())
                            .child(notice.clone()),
                    )
                    .when(!state.refreshing && state.transfer.is_none(), |d| {
                        d.child(
                            ui::button("market-retry", "重试")
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_market(cx))),
                        )
                    }),
            );
        }
        let Some(index) = &state.index else {
            return body.child(div().h(px(160.)).child(if state.refreshing {
                ui::empty_state("package", "正在获取插件目录", "首次加载可能需要几秒钟")
            } else {
                ui::empty_state(
                    "package",
                    "没有可用的目录",
                    "请检查网络或在右上角修改市场地址",
                )
            }));
        };
        let inventory = Inventory::current();
        let query = state.search.read(cx).value().trim().to_lowercase();
        let categories: BTreeSet<_> = index.plugins.iter().map(|e| e.category.clone()).collect();
        let selected = state.category.clone();
        let handle = cx.weak_entity();
        let category_menu = ui::SelectButton::new(
            "market-category",
            selected.clone().unwrap_or_else(|| "全部分类".into()),
        )
        .max_w(px(150.))
        .popup_menu(move |menu, _, _| {
            let mut menu = menu.max_h(px(280.)).scrollable(true);
            for category in std::iter::once(None).chain(categories.iter().cloned().map(Some)) {
                let handle = handle.clone();
                let text = category.clone().unwrap_or_else(|| "全部分类".into());
                menu = menu.item(
                    PopupMenuItem::new(text)
                        .checked(selected == category)
                        .on_click(move |_, _, cx| {
                            let _ = handle.update(cx, |this, cx| {
                                this.market.category = category.clone();
                                this.market.page = 0;
                                cx.notify();
                            });
                        }),
                );
            }
            menu
        });
        body = body.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .relative()
                        .children(ui::layout_probe("market-search"))
                        .child(ui::form_input(&state.search).w_full().min_w_0()),
                )
                .child(
                    div()
                        .flex_none()
                        .relative()
                        .children(ui::layout_probe("market-category"))
                        .child(category_menu),
                ),
        );
        let hits: Vec<_> = index
            .plugins
            .iter()
            .enumerate()
            .filter(|(_, e)| e.matches(&query, state.category.as_deref()))
            .collect();
        let updates = hits
            .iter()
            .filter(|(_, e)| matches!(e.status(&inventory), InstallStatus::Update(_)))
            .count();
        let origin = match state.origin {
            Origin::Cache => "缓存目录",
            Origin::Online => "在线目录",
            Origin::Snapshot => "随版本提供的目录",
        };
        let mut summary = format!("{origin} · {} 项", hits.len());
        if updates > 0 {
            summary.push_str(&format!(" · {updates} 项可更新"));
        }
        if state.refreshing {
            summary.push_str(" · 刷新中…");
        } else if !index.updated_at.is_empty() {
            summary.push_str(&format!(" · {}", index.updated_at));
        }
        if let Some(source) = &self.settings.plugin_market_url
            && let Ok(url) = market::https_url(source)
            && let Some(host) = url.host_str()
        {
            summary.push_str(&format!(" · {host}"));
        }
        body = body.child(ui::overflow_text(
            "market-origin",
            summary,
            12.,
            FontWeight::NORMAL,
            ui::tokens::text_secondary(),
            None,
            true,
        ));
        if hits.is_empty() {
            return body.child(div().h(px(150.)).child(ui::empty_state(
                "search",
                "没有匹配的插件",
                "尝试其他关键词或分类",
            )));
        }
        let pages = hits.len().div_ceil(PER_PAGE);
        let page = state.page.min(pages - 1);
        for &(i, entry) in hits.iter().skip(page * PER_PAGE).take(PER_PAGE) {
            body = body.child(self.market_card(i, entry, &inventory, cx));
        }
        if pages > 1 {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(
                        ui::icon_button("market-prev", "arrow-left", "上一页")
                            .when(page > 0, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.market.page = page - 1;
                                    this.scrollers.settings_form.reset_scroll();
                                    cx.notify();
                                }))
                            })
                            .when(page == 0, |d| d.opacity(0.35).cursor_default()),
                    )
                    .child(label(format!("{} / {pages}", page + 1)))
                    .child(
                        ui::icon_button("market-next", "chevron-right", "下一页")
                            .when(page + 1 < pages, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.market.page = page + 1;
                                    this.scrollers.settings_form.reset_scroll();
                                    cx.notify();
                                }))
                            })
                            .when(page + 1 == pages, |d| d.opacity(0.35).cursor_default()),
                    ),
            );
        }
        body
    }

    fn market_card(
        &self,
        i: usize,
        entry: &MarketPlugin,
        inventory: &Inventory,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = entry.id.clone();
        let status = entry.status(inventory);
        let transfer = self.market.transfer.as_ref().filter(|t| t.id == id);
        let expanded = self.market.expanded.as_ref() == Some(&id);
        let glyph = if entry.permissions.iter().any(|p| p == "musicUrl") {
            "music-2"
        } else if entry.permissions.iter().any(|p| p == "workflow") {
            "layers"
        } else {
            "plug"
        };
        let meta = [
            entry.category.as_str(),
            entry.author.as_str(),
            &format!("v{}", entry.version),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(ui::overflow_text(
                ("market-title", i),
                entry.name.clone(),
                14.,
                FontWeight::SEMIBOLD,
                ui::tokens::text(),
                None,
                true,
            ))
            .child(ui::overflow_text(
                ("market-meta", i),
                meta,
                12.,
                FontWeight::NORMAL,
                ui::tokens::text_secondary(),
                None,
                true,
            ));
        let mut actions = div().flex().items_center().gap(px(6.)).flex_none();
        if let Some(item) = transfer {
            let progress = if item.received == entry.size {
                "校验中…".into()
            } else {
                format!("{}%", item.received * 100 / entry.size)
            };
            actions = actions.child(label(progress)).child(
                ui::icon_button(("market-cancel", i), "x", "取消安装")
                    .size(px(ui::metrics::CONTROL_H))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.market.cancel_download();
                        cx.notify();
                    })),
            );
        } else {
            match status {
                InstallStatus::New | InstallStatus::Update(_) => {
                    let name = if matches!(status, InstallStatus::New) {
                        "安装"
                    } else {
                        "更新"
                    };
                    let enabled = self.market.transfer.is_none() && !self.package_import_busy;
                    let key = id.clone();
                    actions = actions.child(
                        ui::primary_button_state(("market-install", i), "download", name, enabled)
                            .relative()
                            .when(i == 0, |d| d.children(ui::layout_probe("market-install")))
                            .when(enabled, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.prepare_market_install(&key, cx)
                                }))
                            }),
                    );
                }
                InstallStatus::Installed(_) => {
                    actions = actions
                        .child(ui::icon("check", 14., ui::tokens::success()))
                        .child(label("已安装"));
                }
                InstallStatus::Incompatible(_) => {
                    actions = actions.child(label("需升级应用"));
                }
                InstallStatus::Subscribed => {
                    actions = actions.child(label("订阅管理"));
                }
            }
        }
        actions = actions.child(
            ui::icon_button_active(("market-info", i), "info", "插件详情与权限", expanded)
                .size(px(ui::metrics::CONTROL_H))
                .when(i == 0, |d| d.children(ui::layout_probe("market-info")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.market.expanded = (!expanded).then(|| id.clone());
                    cx.notify();
                })),
        );
        let mut card = ui::components::card_surface()
            .w_full()
            .min_w_0()
            .p(px(15.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(40.))
                            .flex_none()
                            .rounded(px(11.))
                            .bg(ui::tokens::accent_soft())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::icon(glyph, 20., ui::tokens::accent())),
                    )
                    .child(title)
                    .child(actions),
            );
        if !entry.description.is_empty() {
            let description = if !expanded && entry.description.chars().nth(130).is_some() {
                format!(
                    "{}…",
                    entry.description.chars().take(130).collect::<String>()
                )
            } else {
                entry.description.clone()
            };
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(ui::tokens::text_secondary())
                    .child(description),
            );
        }
        let permissions = entry
            .permissions
            .iter()
            .map(|perm| market::permission_label(perm))
            .collect::<Vec<_>>();
        let size = if entry.size >= 1_048_576 {
            format!("{:.1} MB", entry.size as f64 / 1_048_576.)
        } else {
            format!("{} KB", entry.size.div_ceil(1024))
        };
        let access = if permissions.is_empty() {
            "未声明权限".into()
        } else {
            permissions.join("、")
        };
        card = card.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(expanded, |d| {
                            d.text_size(px(12.))
                                .text_color(ui::tokens::text_secondary())
                                .child(format!("声明权限 · {access}"))
                        })
                        .when(!expanded, |d| {
                            d.child(ui::overflow_text(
                                ("market-permissions", i),
                                format!("声明权限 · {access}"),
                                11.5,
                                FontWeight::NORMAL,
                                ui::tokens::text_secondary(),
                                None,
                                true,
                            ))
                        }),
                )
                .child(label(size)),
        );
        if let Some(note) = match status {
            InstallStatus::Incompatible(min) => Some(format!("需要 MusicDesk v{min} 或更新版本")),
            InstallStatus::Update(current) => {
                Some(format!("当前已安装 v{current}，更新前可查看变更与冲突。"))
            }
            InstallStatus::Subscribed => Some("此插件由订阅更新，请在「已安装」中管理。".into()),
            InstallStatus::Installed(version) if version != entry.version => {
                Some(format!("当前版本 v{version}"))
            }
            _ => None,
        } {
            card = card.child(label(note));
        }
        if expanded {
            let digest = entry.sha256.clone();
            let host = market::https_url(&entry.package_url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default();
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .border_t_1()
                    .border_color(ui::tokens::border_soft())
                    .pt(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(ui::tokens::text_secondary())
                    .child(ui::overflow_text(
                        ("market-id", i),
                        format!("ID · {}", entry.id),
                        12.,
                        FontWeight::NORMAL,
                        ui::tokens::text_secondary(),
                        None,
                        true,
                    ))
                    .child(ui::overflow_text(
                        ("market-domain", i),
                        format!("下载来源 · {host}"),
                        12.,
                        FontWeight::NORMAL,
                        ui::tokens::text_secondary(),
                        None,
                        true,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().child(ui::overflow_text(
                                ("market-sha", i),
                                format!("SHA-256 · {}", entry.sha256),
                                11.5,
                                FontWeight::NORMAL,
                                ui::tokens::text_secondary(),
                                None,
                                true,
                            )))
                            .child(
                                ui::icon_button(
                                    ("market-copy-digest", i),
                                    "copy",
                                    "复制 SHA-256 校验值",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            digest.clone(),
                                        ));
                                        this.show_toast("已复制 SHA-256 校验值", false, cx);
                                    },
                                )),
                            ),
                    )
                    .when(!entry.tags.is_empty(), |d| {
                        d.child(label(entry.tags.join(" · ")))
                    })
                    .when_some(
                        entry.homepage.clone().filter(|s| !s.is_empty()),
                        |d, link| {
                            d.child(
                                div().flex().child(
                                    ui::button(("market-home", i), "插件主页")
                                        .on_click(move |_, _, cx| cx.open_url(&link)),
                                ),
                            )
                        },
                    ),
            );
        }
        card
    }
}
