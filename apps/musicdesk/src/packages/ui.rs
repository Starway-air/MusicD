use super::{
    ExternalActionUsage, ExternalPluginUsage, ImportItemKind, ImportItemPreview, ImportItemStatus,
    ImportOptions, ImportPreview, ManagedAssetKind, PackageMeta, PackageOverview,
    PackageSourceKind, UninstallMode, UninstallPlan, backup,
};
use crate::{
    MusicDesk, Page, overlays::Overlay, plugins, preferences::SettingsPage, theme_rgba, ui,
};
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{
    StyledExt,
    input::{InputState, TextInput},
    scroll::ScrollbarAxis,
};

pub(crate) struct PackageUiState {
    pub(crate) import_input: Entity<InputState>,
    pub(crate) import_error: Option<String>,
    pub(crate) import_previews: Vec<ImportPreview>,
    pub(crate) import_options: Vec<ImportOptions>,
    pub(crate) import_active_index: usize,
    pub(crate) import_show_advanced: bool,
    pub(crate) uninstall_plan: Option<UninstallPlan>,
    pub(crate) action_delete_pending: Option<(Vec<String>, Vec<ExternalActionUsage>)>,
    pub(crate) plugin_delete_pending: Option<(String, Vec<ExternalPluginUsage>)>,
    pub(crate) details_show_advanced: bool,
    pub(crate) sync_busy: bool,
    pub(crate) export_busy: bool,
    export_items: Vec<backup::Item>,
    export_selected: backup::Selection,
    export_error: Option<String>,
    export_report: Option<backup::Report>,
}

impl PackageUiState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<MusicDesk>) -> Self {
        let import_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴订阅链接、.mdpkg / JSON 内容、LX 音源脚本或 .mdaction.js")
        });
        Self {
            import_input,
            import_error: None,
            import_previews: Vec::new(),
            import_options: Vec::new(),
            import_active_index: 0,
            import_show_advanced: false,
            uninstall_plan: None,
            action_delete_pending: None,
            plugin_delete_pending: None,
            details_show_advanced: false,
            sync_busy: false,
            export_busy: false,
            export_items: Vec::new(),
            export_selected: Default::default(),
            export_error: None,
            export_report: None,
        }
    }

    pub(crate) fn clear_import_stage(&mut self) {
        self.import_error = None;
        self.import_previews.clear();
        self.import_options.clear();
        self.import_active_index = 0;
        self.import_show_advanced = false;
    }

    pub(crate) fn clear_export_stage(&mut self) {
        self.export_items.clear();
        self.export_selected.clear();
        self.export_error = None;
        self.export_report = None;
    }

    pub(crate) fn clear_uninstall_stage(&mut self) {
        self.uninstall_plan = None;
        self.action_delete_pending = None;
        self.plugin_delete_pending = None;
    }
}

fn source_kind_label(kind: PackageSourceKind) -> &'static str {
    match kind {
        PackageSourceKind::MusicDeskPackage => "扩展包",
        PackageSourceKind::MixedZip => "压缩包",
        PackageSourceKind::LxScript => "LX 音源",
        PackageSourceKind::LyricoBundle => "Lyrico 音源",
        PackageSourceKind::FoliumSource => "Folium 音源",
        PackageSourceKind::LegacyAction => "工作台动作",
        PackageSourceKind::LegacyWorkflow => "自动流程",
    }
}

fn item_kind_label(kind: ImportItemKind) -> &'static str {
    match kind {
        ImportItemKind::DownloadPlugin => "下载 / 搜索源",
        ImportItemKind::MetaPlugin => "标签 / 歌词 / 封面源",
        ImportItemKind::Action => "工作台动作",
        ImportItemKind::Workflow => "自动流程",
    }
}

fn item_selected(options: &ImportOptions, item: &ImportItemPreview) -> bool {
    match item.kind {
        ImportItemKind::DownloadPlugin | ImportItemKind::MetaPlugin => {
            options.selected_plugins.contains(&item.id)
        }
        ImportItemKind::Action => options.selected_actions.contains(&item.id),
        ImportItemKind::Workflow => options.selected_workflows.contains(&item.id),
    }
}

fn toggle_item_selected(options: &mut ImportOptions, kind: ImportItemKind, id: &str) {
    let set = match kind {
        ImportItemKind::DownloadPlugin | ImportItemKind::MetaPlugin => {
            &mut options.selected_plugins
        }
        ImportItemKind::Action => &mut options.selected_actions,
        ImportItemKind::Workflow => &mut options.selected_workflows,
    };
    if !set.remove(id) {
        set.insert(id.to_owned());
    }
}

fn selected_count_for(options: &ImportOptions) -> usize {
    options.selected_plugins.len()
        + options.selected_actions.len()
        + options.selected_workflows.len()
}

pub(crate) fn package_dialog_panel(
    id: &'static str,
    max_width: f32,
    max_height: f32,
    header: Div,
    body: AnyElement,
    footer: Div,
) -> Stateful<Div> {
    ui::dialog_panel()
        .id(id)
        .w_full()
        .max_w(px(max_width))
        .h_full()
        .max_h(px(max_height))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(ui::layout_probe(id))
        .child(
            header
                .relative()
                .children(ui::layout_probe(format!("{id}-header"))),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .children(ui::layout_probe(format!("{id}-body")))
                .child(
                    div().size_full().overflow_y_scrollbar().child(
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .flex_none()
                            .pl(px(18.))
                            .pr(px(ui::metrics::SCROLLBAR_GUTTER))
                            .py(px(14.))
                            .child(body)
                            .children(ui::layout_probe(format!("{id}-content"))),
                    ),
                ),
        )
        .child(
            footer
                .relative()
                .children(ui::layout_probe(format!("{id}-footer"))),
        )
}

fn pill_badge(label: impl Into<SharedString>, tone: &'static str) -> Div {
    let (bg, fg) = match tone {
        "accent" => (ui::tokens::accent_soft(), ui::tokens::accent()),
        "danger" => (theme_rgba(0xd8565618, 0xf0736f24), ui::tokens::danger()),
        "warn" => (
            theme_rgba(0xd9822b1a, 0xf0a64b26),
            crate::theme_color(0xb05f0e, 0xf2b46b),
        ),
        _ => (ui::tokens::subtle(), ui::tokens::text_secondary()),
    };
    div()
        .flex_none()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(99.))
        .bg(bg)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.into())
}

fn format_timestamp(ts: u64) -> String {
    if ts == 0 {
        return "尚未检查".into();
    }
    chrono::DateTime::<chrono::Utc>::from_timestamp(ts as i64, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "未知".into())
}

impl MusicDesk {
    #[cfg(debug_assertions)]
    pub(crate) fn export_stage_cleared_for_probe(&self) -> bool {
        self.package_ui.export_items.is_empty()
            && self.package_ui.export_selected.is_empty()
            && self.package_ui.export_error.is_none()
            && self.package_ui.export_report.is_none()
    }

    pub(crate) fn bulk_export_button(id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        ui::icon_button(id, "file-output", "批量导出为 ZIP")
            .on_click(cx.listener(|this, _, window, cx| this.open_bulk_export(window, cx)))
    }

    pub(crate) fn open_bulk_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_open(Overlay::BulkExport) {
            return;
        }
        self.package_ui.clear_export_stage();
        let packages = super::manager::registered_packages(&plugins::summaries());
        self.package_ui.export_items = backup::inventory(&packages, &self.workbench_state);
        self.package_ui.export_selected = self
            .package_ui
            .export_items
            .iter()
            .map(backup::Item::key)
            .collect();
        self.open_overlay(Overlay::BulkExport, cx);
        self.focus_handle.focus(window, cx);
    }

    fn set_export_selection(
        &mut self,
        group: Option<backup::Group>,
        select: bool,
        cx: &mut Context<Self>,
    ) {
        for item in self
            .package_ui
            .export_items
            .iter()
            .filter(|item| group.is_none_or(|group| item.group == group))
        {
            if select {
                self.package_ui.export_selected.insert(item.key());
            } else {
                self.package_ui.export_selected.remove(&item.key());
            }
        }
        cx.notify();
    }

    fn write_bulk_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.package_ui.export_busy
            || self.folder_dialog_open
            || self.package_ui.export_selected.is_empty()
        {
            return;
        }
        let selection = self.package_ui.export_selected.clone();
        let workbench = self.workbench_state.clone();
        self.package_ui.export_busy = true;
        self.package_ui.export_error = None;
        self.package_ui.export_report = None;
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window)
            .add_filter("MusicDesk 备份 ZIP", &["zip"])
            .set_file_name(format!(
                "musicdesk-backup-{}.zip",
                chrono::Local::now().format("%Y%m%d")
            ));
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let result = if let Some(file) = dialog.save_file().await {
                let mut path = file.path().to_owned();
                if !path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
                {
                    path.as_mut_os_string().push(".zip");
                }
                Some(
                    runtime
                        .spawn_blocking(move || {
                            let catalog = plugins::catalog();
                            let packages = super::manager::registered_packages(&catalog);
                            let (bytes, report) =
                                backup::build(&packages, &catalog, &workbench, &selection)?;
                            backup::save(&path, &bytes)?;
                            Ok::<_, anyhow::Error>(report)
                        })
                        .await
                        .map_err(anyhow::Error::from)
                        .and_then(|result| result),
                )
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                this.package_ui.export_busy = false;
                match result {
                    Some(Ok(report)) if report.skipped.is_empty() => {
                        this.show_toast(&report.summary(), false, cx);
                        this.close_overlay(Overlay::BulkExport, cx);
                    }
                    Some(Ok(report)) => {
                        this.show_toast(
                            &format!(
                                "{}，跳过 {} 项，详情见弹窗",
                                report.summary(),
                                report.skipped.len()
                            ),
                            false,
                            cx,
                        );
                        this.package_ui.export_report = Some(report);
                    }
                    Some(Err(error)) => {
                        let message = format!("导出失败：{}", plugins::diagnostic(&error));
                        this.show_toast(&message, true, cx);
                        this.package_ui.export_error = Some(message);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_bulk_export_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.package_ui.export_busy;
        let selected = self.package_ui.export_selected.len();
        let available = self.package_ui.export_items.len();
        let close = |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.close_overlay(Overlay::BulkExport, cx);
        };
        let header = ui::dialog_header(
            "批量导出为 ZIP",
            Some("API Key 与系统凭据绝不会写入压缩包。".into()),
            Some(
                ui::icon_button("bulk-export-close", "x", "关闭")
                    .when(!busy, |button| button.on_click(cx.listener(close)))
                    .when(busy, |button| button.opacity(0.45).cursor_default())
                    .into_any_element(),
            ),
        );
        let mut body = div().w_full().min_w_0().flex().flex_col().gap(px(12.));
        if let Some(report) = &self.package_ui.export_report {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .bg(ui::tokens::subtle())
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .child(report.summary())
                    .children(report.skipped.iter().map(|reason| {
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.))
                            .child(reason.clone())
                    })),
            );
        }
        if let Some(error) = &self.package_ui.export_error {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .text_color(ui::tokens::danger())
                    .text_size(px(12.))
                    .child(error.clone()),
            );
        }
        if available == 0 {
            body = body.child(
                div()
                    .w_full()
                    .min_h(px(230.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::empty_state(
                        "file-output",
                        "没有可导出的资产",
                        "安装扩展包、创建动作或保存流程后，即可在这里备份。",
                    )),
            );
        } else {
            body = body.child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .children(ui::layout_probe("bulk-export-summary"))
                    .child(
                        div()
                            .flex_1()
                            .flex_basis(px(0.))
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(ui::tokens::text_secondary())
                            .whitespace_nowrap()
                            .truncate()
                            .child(format!("可备份资产 · 已选 {selected} / {available} 项")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                ui::button("bulk-export-select-all", "全选")
                                    .h(px(ui::metrics::CONTROL_H_SM))
                                    .px(px(12.))
                                    .text_size(px(12.))
                                    .when(!busy && selected < available, |button| {
                                        button.on_click(cx.listener(|this, _, _, cx| {
                                            this.set_export_selection(None, true, cx)
                                        }))
                                    })
                                    .when(busy || selected == available, |button| {
                                        button.opacity(0.45).cursor_default()
                                    }),
                            )
                            .child(
                                ui::button("bulk-export-clear", "清空")
                                    .h(px(ui::metrics::CONTROL_H_SM))
                                    .px(px(12.))
                                    .text_size(px(12.))
                                    .when(!busy && selected > 0, |button| {
                                        button.on_click(cx.listener(|this, _, _, cx| {
                                            this.set_export_selection(None, false, cx)
                                        }))
                                    })
                                    .when(busy || selected == 0, |button| {
                                        button.opacity(0.45).cursor_default()
                                    }),
                            ),
                    ),
            );
            for (group_index, group) in backup::Group::ALL.into_iter().enumerate() {
                let items = self
                    .package_ui
                    .export_items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.group == group)
                    .collect::<Vec<_>>();
                let count = items.len();
                if count == 0 {
                    continue;
                }
                let marked = items
                    .iter()
                    .filter(|(_, item)| self.package_ui.export_selected.contains(&item.key()))
                    .count();
                let rows = items
                    .into_iter()
                    .map(|(index, item)| {
                        let key = item.key();
                        let checked = self.package_ui.export_selected.contains(&key);
                        div()
                            .id(("bulk-export-item", index))
                            .relative()
                            .w_full()
                            .min_w_0()
                            .px(px(14.))
                            .py(px(10.))
                            .cursor_pointer()
                            .when(checked, |row| row.bg(ui::tokens::accent_soft()))
                            .hover(move |style| {
                                style.bg(if checked {
                                    ui::tokens::accent_soft()
                                } else {
                                    ui::tokens::subtle()
                                })
                            })
                            .when(!busy, |row| {
                                row.on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.package_ui.export_selected.remove(&key) {
                                        this.package_ui.export_selected.insert(key.clone());
                                    }
                                    cx.notify();
                                }))
                            })
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .children(ui::layout_probe(format!("bulk-export-row-{index}")))
                            .child(
                                div()
                                    .size(px(15.))
                                    .flex_none()
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(if checked {
                                        ui::tokens::accent()
                                    } else {
                                        theme_rgba(0x00000038, 0xffffff40)
                                    })
                                    .bg(if checked {
                                        ui::tokens::accent()
                                    } else {
                                        ui::tokens::canvas()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(checked, |d| {
                                        d.child(ui::icon("check", 11., ui::tokens::accent_fg()))
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex_basis(px(0.))
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .w_full()
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ui::tokens::text())
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(item.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .text_size(px(11.5))
                                            .line_height(px(16.))
                                            .text_color(ui::tokens::text_secondary())
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(item.summary.clone()),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect();
                body =
                    body.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .flex_none()
                                    .px(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .children(ui::layout_probe(format!(
                                        "bulk-export-group-header-{group_index}"
                                    )))
                                    .child(
                                        div()
                                            .relative()
                                            .flex_1()
                                            .flex_basis(px(0.))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .children(ui::layout_probe(format!(
                                                "bulk-export-group-title-{group_index}"
                                            )))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .text_size(px(12.5))
                                                    .line_height(px(18.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(ui::tokens::text_secondary())
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(format!(
                                                        "{} · {marked}/{count}",
                                                        group.label()
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .relative()
                                            .flex_none()
                                            .children(ui::layout_probe(format!(
                                                "bulk-export-group-toggle-{group_index}"
                                            )))
                                            .child(
                                                ui::check_toggle(
                                                    ("bulk-export-group", group_index),
                                                    "全选本组",
                                                    marked == count,
                                                )
                                                .when(!busy, |button| {
                                                    button.on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.set_export_selection(
                                                                Some(group),
                                                                marked < count,
                                                                cx,
                                                            )
                                                        },
                                                    ))
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .flex_none()
                                    .children(ui::layout_probe(format!(
                                        "bulk-export-group-card-{group_index}"
                                    )))
                                    .child(ui::group(None, rows)),
                            ),
                    );
            }
        }
        let can_export = selected > 0 && !busy;
        let footer = ui::dialog_footer(
            Some(if busy {
                "正在准备或写入备份…".into()
            } else {
                format!("已选择 {selected} / {available} 项")
            }),
            vec![
                ui::button(
                    "bulk-export-cancel",
                    if self.package_ui.export_report.is_some() {
                        "关闭"
                    } else {
                        "取消"
                    },
                )
                .when(!busy, |button| button.on_click(cx.listener(close)))
                .when(busy, |button| button.opacity(0.45).cursor_default())
                .into_any_element(),
                ui::primary_button("bulk-export-confirm", "file-output", "导出 ZIP")
                    .when(can_export, |button| {
                        button.on_click(
                            cx.listener(|this, _, window, cx| this.write_bulk_export(window, cx)),
                        )
                    })
                    .when(!can_export, |button| button.opacity(0.45).cursor_default())
                    .into_any_element(),
            ],
        );
        let panel = package_dialog_panel(
            "bulk-export-panel",
            620.,
            if available == 0 { 380. } else { 680. },
            header,
            body.into_any_element(),
            footer,
        );
        self.package_dialog_scrim(
            Overlay::BulkExport,
            "bulk-export-backdrop",
            "bulk-export-enter",
            panel,
            cx,
        )
    }

    fn package_dialog_scrim(
        &self,
        overlay: Overlay,
        id: &'static str,
        entrance: &'static str,
        panel: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ui::modal_scrim(id)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if !this.overlay_dismiss_blocked(overlay) {
                        this.close_overlay(overlay, cx);
                    }
                }),
            )
            .child(ui::dialog_entrance(entrance, panel))
            .into_any_element()
    }

    pub(crate) fn open_unified_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.package_import_busy {
            self.package_ui.clear_import_stage();
            self.package_ui
                .import_input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.open_overlay(Overlay::UnifiedImport, cx);
    }

    pub(crate) fn open_package_by_id(
        &mut self,
        package_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let catalog = plugins::summaries();
        let overviews = super::list_packages(&catalog, &self.workbench_state);
        if let Some(overview) = overviews.into_iter().find(|o| o.package.id == package_id) {
            let interval = overview.package.interval_hours.to_string();
            let name = overview.package.display_name().to_owned();
            self.plugin_selected_group = Some(package_id.to_owned());
            self.package_ui.details_show_advanced = false;
            self.plugin_interval
                .update(cx, |s, cx| s.set_value(interval, window, cx));
            self.plugin_package_rename_input
                .update(cx, |s, cx| s.set_value(name, window, cx));
            self.open_settings(cx);
            self.navigate_settings(SettingsPage::PluginGroup, cx);
        }
    }

    pub(crate) fn unified_import_pick_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.package_import_busy || self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window).add_filter(
            "MusicDesk 扩展包与来源 (.mdpkg / .zip / .js / .json)",
            &["mdpkg", "zip", "js", "json"],
        );
        cx.spawn(async move |this, cx| {
            let picked = dialog.pick_files().await;
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(files) = picked {
                    let inputs: Vec<String> = files
                        .into_iter()
                        .map(|file| file.path().to_string_lossy().into_owned())
                        .collect();
                    if !inputs.is_empty() {
                        this.unified_import_parse_inputs(inputs, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn unified_import_parse_text(&mut self, raw: String, cx: &mut Context<Self>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.package_ui.import_error =
                Some("请选择文件，或输入订阅链接 / 脚本 / JSON 内容".into());
            cx.notify();
            return;
        }
        let inputs = if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && trimmed.lines().all(|line| {
                let line = line.trim();
                line.is_empty() || line.starts_with("https://") || line.starts_with("http://")
            }) {
            trimmed
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            vec![raw]
        };
        self.unified_import_parse_inputs(inputs, cx);
    }

    pub(crate) fn unified_import_parse_inputs(
        &mut self,
        inputs: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.package_import_busy || inputs.is_empty() {
            return;
        }
        self.package_import_busy = true;
        self.package_ui.clear_import_stage();
        let workbench = self.workbench_state.clone();
        let task = self.runtime.spawn(async move {
            let installed_actions = workbench.revisions();
            let mut parsed = Vec::new();
            let mut errors = Vec::new();
            for input in inputs {
                match backup::parse_input(input, &installed_actions).await {
                    Ok(groups) => parsed.extend(groups),
                    Err(err) => errors.push(plugins::diagnostic(&err)),
                }
            }
            let catalog = plugins::catalog();
            let previews = parsed
                .into_iter()
                .map(|package| super::build_import_preview(package, &catalog, &workbench))
                .collect::<Vec<_>>();
            (previews, errors)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.package_import_busy = false;
                match result {
                    Ok((previews, errors)) => {
                        if previews.is_empty() {
                            this.package_ui.import_error = Some(if errors.is_empty() {
                                "未找到可导入的扩展包、插件、动作或流程".into()
                            } else {
                                errors.join("；")
                            });
                        } else {
                            let options: Vec<ImportOptions> = previews
                                .iter()
                                .map(ImportOptions::default_from_preview)
                                .collect();
                            this.package_ui.import_previews = previews;
                            this.package_ui.import_options = options;
                            this.package_ui.import_active_index = 0;
                            if !errors.is_empty() {
                                this.package_ui.import_error =
                                    Some(format!("部分文件解析失败：{}", errors.join("；")));
                            }
                        }
                    }
                    Err(err) => {
                        this.package_ui.import_error = Some(format!("解析任务中断：{err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn unified_import_commit(&mut self, cx: &mut Context<Self>) {
        if self.package_import_busy || self.package_ui.import_previews.is_empty() {
            return;
        }
        let groups = self
            .package_ui
            .import_previews
            .iter()
            .cloned()
            .zip(self.package_ui.import_options.iter().cloned())
            .filter(|(_, options)| selected_count_for(options) > 0)
            .collect::<Vec<_>>();
        if groups.is_empty() {
            return;
        }
        self.package_import_busy = true;
        self.package_ui.import_error = None;
        let mut workbench = self.workbench_state.clone();
        let task = self.runtime.spawn_blocking(move || {
            let outcome = super::commit_import_groups(groups, &mut workbench)?;
            Ok::<_, anyhow::Error>((outcome, workbench))
        });
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                this.package_import_busy = false;
                match result {
                    Ok((outcome, workbench)) => {
                        if workbench.generation >= this.workbench_state.generation {
                            this.workbench_state = workbench;
                        }
                        let message = if outcome.installed_plugins
                            + outcome.installed_actions
                            + outcome.installed_workflows
                            == 0
                        {
                            format!("内容无变化，已跳过 {} 项", outcome.skipped_unchanged)
                        } else {
                            format!(
                                "导入完成：{} 个插件 · {} 个动作 · {} 个流程",
                                outcome.installed_plugins,
                                outcome.installed_actions,
                                outcome.installed_workflows
                            )
                        };
                        this.settings_status = message.clone();
                        this.show_toast(&message, false, cx);
                        this.close_overlay(Overlay::UnifiedImport, cx);
                    }
                    Err(error) => {
                        let message = format!("导入失败：{}", plugins::diagnostic(&error));
                        this.package_ui.import_error = Some(message.clone());
                        this.show_toast(&message, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_package_uninstall(&mut self, package_id: &str, cx: &mut Context<Self>) {
        let catalog = plugins::summaries();
        match super::analyze_uninstall(package_id, &catalog, &self.workbench_state) {
            Ok(plan) => {
                self.package_ui.clear_uninstall_stage();
                self.package_ui.uninstall_plan = Some(plan);
                self.open_overlay(Overlay::PackageUninstall, cx);
            }
            Err(err) => {
                let message = format!("分析卸载依赖失败：{}", plugins::diagnostic(&err));
                self.settings_status = message.clone();
                self.show_toast(&message, true, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn request_plugin_delete(
        &mut self,
        plugin: &plugins::Plugin,
        cx: &mut Context<Self>,
    ) {
        let usages = super::analyze_plugin_delete_usages(plugin, &self.workbench_state);
        if usages.is_empty() {
            self.confirm_plugin_delete(&plugin.id, cx);
        } else {
            self.package_ui.clear_uninstall_stage();
            self.package_ui.plugin_delete_pending = Some((plugin.id.clone(), usages));
            self.open_overlay(Overlay::PackageUninstall, cx);
        }
    }

    fn confirm_plugin_delete(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        let result = super::on_plugin_deleted(plugin_id);
        if result.is_ok()
            || !plugins::summaries()
                .plugins
                .iter()
                .any(|plugin| plugin.id == plugin_id)
        {
            self.close_overlay(Overlay::PackageUninstall, cx);
            self.plugin_selected = None;
            self.navigate_settings(SettingsPage::Plugins, cx);
        }
        let failed = result.is_err();
        let message = result
            .map(|_| "已移除来源和已保存参数".into())
            .unwrap_or_else(|error| plugins::diagnostic(&error));
        self.settings_status = message.clone();
        self.show_toast(&message, failed, cx);
        cx.notify();
    }

    pub(crate) fn confirm_package_uninstall(
        &mut self,
        mode: UninstallMode,
        cx: &mut Context<Self>,
    ) {
        let Some(plan) = self.package_ui.uninstall_plan.take() else {
            return;
        };
        let package_id = plan.package_id.clone();
        match super::execute_uninstall(&package_id, mode, &mut self.workbench_state) {
            Ok(outcome) => {
                if self.plugin_selected_group.as_deref() == Some(package_id.as_str()) {
                    self.plugin_selected_group = None;
                    if self.settings_page == SettingsPage::PluginGroup {
                        self.navigate_settings(SettingsPage::Plugins, cx);
                    }
                }
                if let Some(sel) = &self.workbench_selected
                    && !self
                        .workbench_state
                        .workflows
                        .iter()
                        .any(|wf| &wf.id == sel)
                {
                    self.workbench_selected = None;
                }
                let mut parts = Vec::new();
                if outcome.removed_plugins > 0 {
                    parts.push(format!("{} 个插件", outcome.removed_plugins));
                }
                if outcome.removed_actions > 0 {
                    parts.push(format!("{} 个动作", outcome.removed_actions));
                }
                if outcome.removed_workflows > 0 {
                    parts.push(format!("{} 个流程", outcome.removed_workflows));
                }
                let mut summary = if parts.is_empty() {
                    "已移除扩展包记录".into()
                } else {
                    format!("已卸载：{}", parts.join(" · "))
                };
                if outcome.detached_actions > 0 || outcome.kept_plugins > 0 {
                    summary.push_str(&format!(
                        "（已保留 {} 个被引用项为独立资产）",
                        outcome.detached_actions + outcome.kept_plugins
                    ));
                }
                self.settings_status = summary.clone();
                self.show_toast(&summary, false, cx);
                self.close_overlay(Overlay::PackageUninstall, cx);
            }
            Err(err) => {
                let message = format!("卸载扩展包失败：{}", plugins::diagnostic(&err));
                self.settings_status = message.clone();
                self.show_toast(&message, true, cx);
                self.package_ui.uninstall_plan = Some(plan);
            }
        }
        cx.notify();
    }

    pub(crate) fn trigger_sync_all_packages(&mut self, cx: &mut Context<Self>) {
        if self.package_ui.sync_busy || self.plugin_busy {
            return;
        }
        self.package_ui.sync_busy = true;
        self.plugin_busy = true;
        let task = self.runtime.spawn(super::update_due_packages(true));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.package_ui.sync_busy = false;
                this.plugin_busy = false;
                match result {
                    Ok(Ok(summary)) => {
                        if summary.updated_items > 0 {
                            this.workbench_state = crate::workbench::load_state();
                        }
                        let mut message = format!(
                            "检查了 {} 个订阅包，更新 {} 项",
                            summary.checked, summary.updated_items
                        );
                        if summary.skipped_local_modifications > 0 {
                            message.push_str(&format!(
                                "，跳过 {} 项本地已修改",
                                summary.skipped_local_modifications
                            ));
                        }
                        if summary.failed > 0 {
                            message.push_str(&format!("，{} 个失败已保留旧版", summary.failed));
                        }
                        this.settings_status = message.clone();
                        this.show_toast(&message, summary.failed > 0, cx);
                    }
                    Ok(Err(err)) => {
                        let message = format!("检查订阅更新失败：{}", plugins::diagnostic(&err));
                        this.settings_status = message.clone();
                        this.show_toast(&message, true, cx);
                    }
                    Err(err) => {
                        let message = format!("更新任务异常：{err}");
                        this.settings_status = message.clone();
                        this.show_toast(&message, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn trigger_sync_single_package(
        &mut self,
        package_id: String,
        force_overwrite_local: bool,
        cx: &mut Context<Self>,
    ) {
        if self.package_ui.sync_busy || self.plugin_busy {
            return;
        }
        self.package_ui.sync_busy = true;
        self.plugin_busy = true;
        let task = self
            .runtime
            .spawn(async move { super::update_package(&package_id, force_overwrite_local).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.package_ui.sync_busy = false;
                this.plugin_busy = false;
                match result {
                    Ok(Ok(sync)) => {
                        if sync.updated_actions > 0 || sync.updated_workflows > 0 {
                            this.workbench_state = crate::workbench::load_state();
                        }
                        if let Some(error) = sync.error {
                            let message = format!("更新失败，已保留旧版：{error}");
                            this.settings_status = message.clone();
                            this.show_toast(&message, true, cx);
                        } else {
                            let total = sync.updated_plugins
                                + sync.updated_actions
                                + sync.updated_workflows;
                            let mut message = if total > 0 {
                                format!("已更新「{}」共 {total} 项", sync.package_name)
                            } else {
                                format!("「{}」已是最新版本", sync.package_name)
                            };
                            if sync.skipped_local_modifications > 0 {
                                message.push_str(&format!(
                                    "（{} 项因本地已修改未覆盖）",
                                    sync.skipped_local_modifications
                                ));
                            }
                            if sync.upstream_removed > 0 {
                                message.push_str(&format!(
                                    "（{} 项上游已下架）",
                                    sync.upstream_removed
                                ));
                            }
                            this.settings_status = message.clone();
                            this.show_toast(&message, false, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        let message = format!("更新失败：{}", plugins::diagnostic(&err));
                        this.settings_status = message.clone();
                        this.show_toast(&message, true, cx);
                    }
                    Err(err) => {
                        let message = format!("更新任务异常：{err}");
                        this.settings_status = message.clone();
                        this.show_toast(&message, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn export_package_zip(
        &mut self,
        package_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_dialog_open {
            return;
        }
        let catalog = plugins::catalog();
        let overviews = super::list_packages(&catalog, &self.workbench_state);
        let Some(overview) = overviews.into_iter().find(|o| o.package.id == package_id) else {
            self.show_toast("扩展包不存在或已被卸载", true, cx);
            return;
        };
        let plugins_list: Vec<_> = catalog
            .plugins
            .into_iter()
            .filter(|p| overview.plugin_ids.contains(&p.id))
            .collect();
        let actions_list: Vec<_> = self
            .workbench_state
            .custom_actions
            .iter()
            .filter(|a| overview.action_ids.contains(&a.id))
            .cloned()
            .collect();
        let workflows_list: Vec<_> = self
            .workbench_state
            .workflows
            .iter()
            .filter(|w| overview.workflow_ids.contains(&w.id))
            .cloned()
            .collect();
        let meta = PackageMeta {
            id: overview.package.id.clone(),
            name: overview.package.display_name().to_owned(),
            version: overview.package.version.clone(),
            author: overview.package.author.clone(),
            description: overview.package.description.clone(),
            homepage: overview.package.homepage.clone(),
            update_url: overview.package.subscription_url.clone(),
        };
        let bytes =
            match super::export_mdpkg_zip(meta, &plugins_list, &actions_list, &workflows_list) {
                Ok(bytes) => bytes,
                Err(err) => {
                    self.show_toast(&format!("打包导出失败：{err:#}"), true, cx);
                    return;
                }
            };
        let safe_name: String = overview
            .package
            .display_name()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let file_name = format!(
            "{}.mdpkg.zip",
            if safe_name.trim_matches('_').is_empty() {
                "musicdesk-package"
            } else {
                &safe_name
            }
        );
        self.folder_dialog_open = true;
        let dialog = crate::folder_dialog::build(window)
            .add_filter("MusicDesk 扩展包 (.mdpkg.zip)", &["zip", "mdpkg"])
            .set_file_name(file_name);
        let runtime = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let picked = dialog.save_file().await;
            let saved = if let Some(file) = picked {
                let path = file.path().to_owned();
                let res = runtime
                    .spawn_blocking(move || std::fs::write(&path, bytes).map(|()| path))
                    .await;
                Some(res)
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(res) = saved {
                    match res {
                        Ok(Ok(path)) => this.show_toast(
                            &format!("已导出扩展包（敏感凭据已自动剔除）：{}", path.display()),
                            false,
                            cx,
                        ),
                        Ok(Err(err)) => this.show_toast(&format!("保存失败：{err}"), true, cx),
                        Err(err) => this.show_toast(&format!("保存任务异常：{err}"), true, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_unified_import_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.package_import_busy;
        let has_preview = !self.package_ui.import_previews.is_empty();
        let attention = super::count_pending_attention();

        let header = ui::dialog_header(
            if has_preview {
                "导入预检确认"
            } else {
                "导入扩展包 / 订阅"
            },
            Some(
                if has_preview {
                    "按原扩展包或独立资产分组，勾选要恢复的项目"
                } else {
                    "支持备份 ZIP、.mdpkg、混装 ZIP、LX / Lyrico、动作与流程或订阅链接"
                }
                .into(),
            ),
            Some(
                ui::icon_button("unified-import-close", "x", "关闭")
                    .when(!busy, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.close_overlay(Overlay::UnifiedImport, cx);
                        }))
                    })
                    .when(busy, |d| d.opacity(0.35).cursor_default())
                    .into_any_element(),
            ),
        );

        let body: AnyElement = if !has_preview {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(14.))
                .when(attention > 0, |body| {
                    body.child(ui::navigation_row(
                        "unified-import-subscription-attention",
                        format!("{attention} 项订阅提醒待处理"),
                        Some("前往扩展包管理查看冲突、上游移除或更新错误".into()),
                    ).when(!busy, |row| row.on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::UnifiedImport, cx);
                        this.open_settings(cx);
                        this.navigate_settings(SettingsPage::Plugins, cx);
                    }))))
                })
                .child(
                    div()
                        .id("unified-import-dropzone")
                        .w_full()
                        .px(px(16.))
                        .py(px(18.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border())
                        .bg(ui::tokens::subtle())
                        .drag_over::<ExternalPaths>(|style, _, _, _| {
                            style
                                .border_color(ui::tokens::accent())
                                .bg(ui::tokens::accent_soft())
                        })
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                            let inputs: Vec<String> = paths
                                .paths()
                                .iter()
                                .map(|p| p.to_string_lossy().into_owned())
                                .collect();
                            if !inputs.is_empty() {
                                this.unified_import_parse_inputs(inputs, cx);
                            }
                        }))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.))
                        .child(ui::icon("package-plus", 26., ui::tokens::accent()))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("拖入文件到此处，或点击下方选择本地包"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(ui::tokens::text_secondary())
                                .child(
                                    ".mdpkg · .zip 混装包 · LX .js · Lyrico .zip · .mdaction.js · .mdflow.json",
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_center()
                                .gap(px(8.))
                                .pt(px(4.))
                                .child(
                                    ui::primary_button(
                                        "unified-import-pick-file",
                                        "file-input",
                                        "选择本地文件",
                                    )
                                    .when(!busy, |d| {
                                        d.on_click(cx.listener(|this, _, window, cx| {
                                            this.unified_import_pick_files(window, cx);
                                        }))
                                    })
                                    .when(busy, |d| d.opacity(0.45).cursor_default()),
                                )
                                .child(
                                    ui::button("unified-import-clipboard", "从剪贴板识别")
                                        .when(!busy, |d| {
                                            d.on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(text) = cx
                                                    .read_from_clipboard()
                                                    .and_then(|item| item.text())
                                                {
                                                    this.unified_import_parse_text(text, cx);
                                                } else {
                                                    this.package_ui.import_error =
                                                        Some("剪贴板中没有文本内容".into());
                                                    cx.notify();
                                                }
                                            }))
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui::tokens::text_secondary())
                                .child("订阅链接或脚本 / JSON 内容"),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .border_1()
                                .border_color(ui::tokens::border_soft())
                                .bg(ui::tokens::subtle())
                                .px(px(10.))
                                .py(px(8.))
                                .child(TextInput::new(&self.package_ui.import_input).w_full().max_w_full().h(px(76.))),
                        ),
                )
                .when(busy, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .text_color(ui::tokens::text_secondary())
                            .child(ui::loading_dots(5.))
                            .child("正在下载、解析并安全校验脚本与清单…"),
                    )
                })
                .when_some(self.package_ui.import_error.clone(), |d, err| {
                    d.child(
                        div()
                            .w_full()
                            .p(px(10.))
                            .rounded(px(ui::metrics::RADIUS_CONTROL))
                            .border_1()
                            .border_color(ui::tokens::danger())
                            .bg(theme_rgba(0xd8565614, 0xf0736f1c))
                            .text_size(px(12.))
                            .text_color(ui::tokens::danger())
                            .child(err),
                    )
                })
                .into_any_element()
        } else {
            let active_idx = self
                .package_ui
                .import_active_index
                .min(self.package_ui.import_previews.len().saturating_sub(1));
            let preview = &self.package_ui.import_previews[active_idx];
            let options = &self.package_ui.import_options[active_idx];

            let mut content = div().w_full().flex().flex_col().gap(px(12.));

            if self.package_ui.import_previews.len() > 1 {
                content = content.child(
                    ui::control_track().flex_wrap().max_w_full().children(
                        self.package_ui
                            .import_previews
                            .iter()
                            .enumerate()
                            .map(|(idx, p)| {
                                ui::track_segment(
                                    ("import-tab", idx),
                                    p.parsed.name.clone(),
                                    idx == active_idx,
                                )
                                .max_w_full()
                                .overflow_hidden()
                                .when(!busy, |button| {
                                    button.on_click(cx.listener(move |this, _, _, cx| {
                                        this.package_ui.import_active_index = idx;
                                        cx.notify();
                                    }))
                                })
                            }),
                    ),
                );
            }

            content = content.child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .bg(ui::tokens::subtle())
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .max_w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(preview.parsed.name.clone()),
                            )
                            .child(pill_badge(
                                source_kind_label(preview.parsed.source_kind),
                                "accent",
                            ))
                            .when(!preview.parsed.version.is_empty(), |d| {
                                d.child(pill_badge(
                                    format!("v{}", preview.parsed.version),
                                    "neutral",
                                ))
                            })
                            .when(preview.parsed.subscription_url.is_some(), |d| {
                                d.child(pill_badge("支持订阅更新", "accent"))
                            }),
                    )
                    .when(!preview.parsed.description.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(ui::tokens::text_secondary())
                                .child(preview.parsed.description.clone()),
                        )
                    })
                    .when_some(preview.parsed.subscription_url.clone(), |d, url| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(ui::tokens::text_tertiary())
                                .truncate()
                                .child(format!("订阅地址：{url}")),
                        )
                    })
                    .when(!preview.permissions_summary.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .pt(px(2.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ui::tokens::text_tertiary())
                                        .child("权限与风险："),
                                )
                                .children(
                                    preview
                                        .permissions_summary
                                        .iter()
                                        .map(|perm| pill_badge(perm.clone(), "warn")),
                                ),
                        )
                    }),
            );

            let kinds = [
                ImportItemKind::DownloadPlugin,
                ImportItemKind::MetaPlugin,
                ImportItemKind::Action,
                ImportItemKind::Workflow,
            ];
            for kind in kinds {
                let matching: Vec<(usize, &ImportItemPreview)> = preview
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.kind == kind)
                    .collect();
                if matching.is_empty() {
                    continue;
                }
                let mut rows = Vec::with_capacity(matching.len());
                for (item_idx, item) in matching {
                    let checked = item_selected(options, item);
                    let id_toggle = item.id.clone();
                    let kind_toggle = item.kind;
                    let (status_label, status_tone) = match &item.status {
                        ImportItemStatus::New => ("新增".to_owned(), "accent"),
                        ImportItemStatus::Upgrade => ("升级".to_owned(), "accent"),
                        ImportItemStatus::Unchanged => ("无变化".to_owned(), "neutral"),
                        ImportItemStatus::VersionConflict => ("版本冲突".to_owned(), "danger"),
                        ImportItemStatus::LocallyModified => ("本地已修改".to_owned(), "warn"),
                        ImportItemStatus::CrossPackageOwner { owner_name, .. } => {
                            (format!("原属「{owner_name}」"), "warn")
                        }
                    };
                    let version_text = match &item.installed_version {
                        Some(old) if old != &item.incoming_version => {
                            format!("v{old} → v{}", item.incoming_version)
                        }
                        Some(old) => format!("v{old}"),
                        None => format!("v{}", item.incoming_version),
                    };
                    rows.push(
                        div()
                            .id(("import-item", active_idx * 1000 + item_idx))
                            .relative()
                            .w_full()
                            .min_w_0()
                            .children(ui::layout_probe(format!("unified-import-row-{item_idx}")))
                            .px(px(12.))
                            .py(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                ui::check_toggle(
                                    ("import-item-chk", active_idx * 1000 + item_idx),
                                    "",
                                    checked,
                                )
                                .when(!busy, |button| {
                                    button.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(opt) =
                                            this.package_ui.import_options.get_mut(active_idx)
                                        {
                                            toggle_item_selected(opt, kind_toggle, &id_toggle);
                                            cx.notify();
                                        }
                                    }))
                                }),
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
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .max_w_full()
                                                    .min_w_0()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate()
                                                    .child(item.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(ui::tokens::text_tertiary())
                                                    .child(version_text),
                                            ),
                                    )
                                    .when(!item.summary.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(ui::tokens::text_secondary())
                                                .truncate()
                                                .child(item.summary.clone()),
                                        )
                                    }),
                            )
                            .child(
                                div().w(px(100.)).flex_none().flex().justify_end().child(
                                    pill_badge(status_label, status_tone)
                                        .max_w_full()
                                        .truncate(),
                                ),
                            )
                            .into_any_element(),
                    );
                }
                content = content.child(ui::group(Some(item_kind_label(kind)), rows));
            }

            if preview.has_conflicts || preview.has_cross_package_conflicts {
                let allow_override = options.allow_override;
                let allow_takeover = options.allow_takeover;
                content = content.child(
                    div()
                        .w_full()
                        .p(px(12.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::danger())
                        .bg(theme_rgba(0xd8565610, 0xf0736f18))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::tokens::danger())
                                .child("检测到冲突，需确认覆盖或归属接管"),
                        )
                        .when(preview.has_conflicts, |d| {
                            d.child(
                                div().flex().items_center().gap(px(8.)).child(
                                    ui::check_toggle(
                                        ("import-allow-override", active_idx),
                                        "强制覆盖版本未升高或本地已修改的项",
                                        allow_override,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(opt) =
                                                this.package_ui.import_options.get_mut(active_idx)
                                            {
                                                opt.allow_override = !opt.allow_override;
                                                cx.notify();
                                            }
                                        },
                                    )),
                                ),
                            )
                        })
                        .when(preview.has_cross_package_conflicts, |d| {
                            d.child(
                                div().flex().items_center().gap(px(8.)).child(
                                    ui::check_toggle(
                                        ("import-allow-takeover", active_idx),
                                        "允许接管原属于其他扩展包的同名资产",
                                        allow_takeover,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(opt) =
                                                this.package_ui.import_options.get_mut(active_idx)
                                            {
                                                opt.allow_takeover = !opt.allow_takeover;
                                                cx.notify();
                                            }
                                        },
                                    )),
                                ),
                            )
                        }),
                );
            }

            let has_subscription = preview.parsed.subscription_url.is_some();
            let preserve_groups = options.preserve_action_groups;
            let auto_update = options.enable_auto_update;
            let customized =
                usize::from(!preserve_groups) + usize::from(has_subscription && !auto_update);
            let adv_summary = if customized == 0 {
                "已使用默认策略".to_owned()
            } else {
                "已调整默认策略".to_owned()
            };
            let adv_header = ui::advanced_toggle_row(
                "import-advanced-toggle",
                "高级配置",
                adv_summary,
                customized,
                false,
                self.package_ui.import_show_advanced,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.package_ui.import_show_advanced = !this.package_ui.import_show_advanced;
                cx.notify();
            }));
            let mut adv_body = vec![
                ui::row(
                    "保留动作原有分组",
                    Some("关闭则将新动作归入未分组".into()),
                    ui::switch(("import-preserve-groups", active_idx), preserve_groups).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(opt) = this.package_ui.import_options.get_mut(active_idx) {
                                opt.preserve_action_groups = !opt.preserve_action_groups;
                                cx.notify();
                            }
                        }),
                    ),
                )
                .into_any_element(),
            ];
            if has_subscription {
                adv_body.push(
                    ui::row(
                        "开启自动检查更新",
                        Some("按间隔后台检查订阅更新，本地已修改项不会被自动覆盖".into()),
                        ui::switch(("import-auto-update", active_idx), auto_update).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(opt) =
                                    this.package_ui.import_options.get_mut(active_idx)
                                {
                                    opt.enable_auto_update = !opt.enable_auto_update;
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .into_any_element(),
                );
            }
            content = content.child(ui::advanced_section(
                adv_header,
                self.package_ui.import_show_advanced,
                adv_body,
            ));

            if !preview.parsed.notes.is_empty() {
                content = content.child(
                    div()
                        .text_size(px(11.))
                        .text_color(ui::tokens::text_tertiary())
                        .child(format!("扫描提示：{}", preview.parsed.notes.join("；"))),
                );
            }

            if let Some(err) = self.package_ui.import_error.clone() {
                content = content.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui::tokens::danger())
                        .child(err),
                );
            }

            content.into_any_element()
        };

        let footer = if !has_preview {
            ui::dialog_footer(
                Some("支持多文件选择、拖放或网络订阅".into()),
                vec![
                    ui::button("unified-import-cancel", "取消")
                        .when(!busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.close_overlay(Overlay::UnifiedImport, cx);
                            }))
                        })
                        .into_any_element(),
                    ui::primary_button("unified-import-parse", "download", "解析并预览")
                        .when(!busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                let raw = this.package_ui.import_input.read(cx).value().to_string();
                                this.unified_import_parse_text(raw, cx);
                            }))
                        })
                        .when(busy, |d| d.opacity(0.45).cursor_default())
                        .into_any_element(),
                ],
            )
        } else {
            let total_selected: usize = self
                .package_ui
                .import_options
                .iter()
                .map(selected_count_for)
                .sum();
            let unresolved_conflict = self
                .package_ui
                .import_previews
                .iter()
                .zip(self.package_ui.import_options.iter())
                .any(|(preview, opt)| {
                    preview.items.iter().any(|item| {
                        item_selected(opt, item)
                            && match item.status {
                                ImportItemStatus::VersionConflict
                                | ImportItemStatus::LocallyModified => !opt.allow_override,
                                ImportItemStatus::CrossPackageOwner { .. } => !opt.allow_takeover,
                                _ => false,
                            }
                    })
                });
            let can_commit = !busy && total_selected > 0 && !unresolved_conflict;
            ui::dialog_footer(
                Some(if busy {
                    "正在写入导入项…".into()
                } else if unresolved_conflict {
                    "请先勾选冲突确认项，或取消勾选冲突条目".into()
                } else {
                    format!("将导入 {total_selected} 项资产")
                }),
                vec![
                    ui::button("unified-import-back", "重新选择")
                        .when(!busy, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.package_ui.clear_import_stage();
                                cx.notify();
                            }))
                        })
                        .when(busy, |button| button.opacity(0.45).cursor_default())
                        .into_any_element(),
                    ui::primary_button(
                        "unified-import-confirm",
                        "check",
                        format!("确认导入（{total_selected}）"),
                    )
                    .when(can_commit, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.unified_import_commit(cx);
                        }))
                    })
                    .when(!can_commit, |d| d.opacity(0.45).cursor_default())
                    .into_any_element(),
                ],
            )
        };

        let panel = package_dialog_panel("unified-import-panel", 620., 680., header, body, footer);
        self.package_dialog_scrim(
            Overlay::UnifiedImport,
            "unified-import-backdrop",
            "unified-import-enter",
            panel,
            cx,
        )
    }

    pub(crate) fn render_package_uninstall_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some((plugin_id, usages)) = self.package_ui.plugin_delete_pending.as_ref() {
            return self.render_plugin_delete_warning_dialog(plugin_id, usages, cx);
        }
        if let Some((action_ids, usages)) = self.package_ui.action_delete_pending.as_ref() {
            return self.render_action_delete_warning_dialog(action_ids, usages, cx);
        }
        let Some(plan) = self.package_ui.uninstall_plan.as_ref() else {
            return div().into_any_element();
        };
        let has_deps = plan.has_external_dependencies();

        let mut body = div().w_full().flex().flex_col().gap(px(12.)).child(
            div()
                .text_size(px(12.5))
                .text_color(ui::tokens::text_secondary())
                .child(format!(
                    "扩展包「{}」包含 {} 个插件、{} 个动作、{} 个流程。卸载后将一并清理其插件凭据。",
                    plan.package_name,
                    plan.plugins.len(),
                    plan.actions.len(),
                    plan.workflows.len(),
                )),
        );

        if has_deps {
            let mut dep_rows = Vec::new();
            for usage in &plan.external_action_usages {
                dep_rows.push(
                    div()
                        .text_size(px(12.))
                        .child(format!(
                            "流程「{}」使用了动作「{}」（{} 个步骤）",
                            usage.workflow_name,
                            usage.action_name,
                            usage.step_ids.len()
                        ))
                        .into_any_element(),
                );
            }
            for usage in &plan.external_plugin_usages {
                dep_rows.push(
                    div()
                        .text_size(px(12.))
                        .child(format!(
                            "流程「{}」指定了插件「{}」（{} 个步骤）",
                            usage.workflow_name,
                            usage.plugin_name,
                            usage.step_ids.len()
                        ))
                        .into_any_element(),
                );
            }
            body = body.child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::danger())
                    .bg(theme_rgba(0xd8565612, 0xf0736f1c))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::tokens::danger())
                            .child("检测到包外流程依赖以下资产"),
                    )
                    .children(dep_rows)
                    .child(
                        div()
                            .pt(px(2.))
                            .text_size(px(11.5))
                            .text_color(ui::tokens::text_secondary())
                            .child("建议选择「保留被引用项」，系统会把这些动作/插件转为独立项，避免现有流程失效。"),
                    ),
            );
        }

        let mut asset_lines = Vec::new();
        for item in &plan.plugins {
            asset_lines.push(format!("插件：{} (v{})", item.name, item.version));
        }
        for item in &plan.actions {
            asset_lines.push(format!("动作：{} (v{})", item.name, item.version));
        }
        for item in &plan.workflows {
            asset_lines.push(format!("流程：{} (v{})", item.name, item.version));
        }
        if !asset_lines.is_empty() {
            body = body.child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .bg(ui::tokens::subtle())
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(asset_lines.into_iter().map(|line| {
                        div()
                            .text_size(px(12.))
                            .text_color(ui::tokens::text_secondary())
                            .truncate()
                            .child(line)
                    })),
            );
        }

        let actions = if has_deps {
            vec![
                ui::button("pkg-uninstall-cancel", "取消")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
                ui::button("pkg-uninstall-force", "强制全部删除")
                    .text_color(ui::tokens::danger())
                    .border_color(ui::tokens::danger())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_package_uninstall(UninstallMode::ForceDeleteAll, cx);
                    }))
                    .into_any_element(),
                ui::primary_button("pkg-uninstall-keep", "unlink", "保留被引用项，删除其余")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_package_uninstall(UninstallMode::KeepReferencedAssets, cx);
                    }))
                    .into_any_element(),
            ]
        } else {
            vec![
                ui::button("pkg-uninstall-cancel", "取消")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
                ui::button("pkg-uninstall-confirm", "确认卸载")
                    .text_color(ui::tokens::danger())
                    .border_color(ui::tokens::danger())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_package_uninstall(UninstallMode::ForceDeleteAll, cx);
                    }))
                    .into_any_element(),
            ]
        };

        let header = ui::dialog_header(
            if has_deps {
                "卸载扩展包（存在外部依赖）"
            } else {
                "确认卸载扩展包"
            },
            None,
            Some(
                ui::icon_button("pkg-uninstall-close", "x", "关闭")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
            ),
        );
        let panel = package_dialog_panel(
            "pkg-uninstall-panel",
            560.,
            620.,
            header,
            body.into_any_element(),
            ui::dialog_footer(None, actions),
        );
        self.package_dialog_scrim(
            Overlay::PackageUninstall,
            "pkg-uninstall-backdrop",
            "pkg-uninstall-enter",
            panel,
            cx,
        )
    }

    fn render_action_delete_warning_dialog(
        &self,
        action_ids: &[String],
        usages: &[ExternalActionUsage],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ids_confirm = action_ids.to_vec();
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ui::tokens::text_secondary())
                    .child("以下流程正在使用待删除的动作，删除后相关步骤将无法运行："),
            )
            .child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::danger())
                    .bg(theme_rgba(0xd8565612, 0xf0736f1c))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(usages.iter().map(|u| {
                        div().text_size(px(12.)).child(format!(
                            "流程「{}」使用动作「{}」（{} 个步骤）",
                            u.workflow_name,
                            u.action_name,
                            u.step_ids.len()
                        ))
                    })),
            );
        let header = ui::dialog_header(
            "动作正被流程使用",
            None,
            Some(
                ui::icon_button("action-delete-warn-close", "x", "关闭")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
            ),
        );
        let footer = ui::dialog_footer(
            None,
            vec![
                ui::button("action-delete-warn-cancel", "取消")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
                ui::button("action-delete-warn-force", "仍然删除")
                    .text_color(ui::tokens::danger())
                    .border_color(ui::tokens::danger())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                        this.workbench_force_delete_actions(&ids_confirm, cx);
                    }))
                    .into_any_element(),
            ],
        );
        let panel = package_dialog_panel(
            "action-delete-warn-panel",
            520.,
            520.,
            header,
            body.into_any_element(),
            footer,
        );
        self.package_dialog_scrim(
            Overlay::PackageUninstall,
            "action-delete-warn-backdrop",
            "action-delete-warn-enter",
            panel,
            cx,
        )
    }

    fn render_plugin_delete_warning_dialog(
        &self,
        plugin_id: &str,
        usages: &[ExternalPluginUsage],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plugin_id = plugin_id.to_owned();
        let header = ui::dialog_header(
            "来源插件正被流程使用",
            None,
            Some(
                ui::icon_button("plugin-delete-warn-close", "x", "关闭")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
            ),
        );
        let plugin_name = usages
            .first()
            .map_or(plugin_id.as_str(), |usage| &usage.plugin_name);
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(crate::workspace::label(format!(
                "删除「{plugin_name}」将移除来源与已保存参数，以下步骤可能无法运行。"
            )))
            .child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::danger())
                    .bg(theme_rgba(0xd8565612, 0xf0736f1c))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(usages.iter().map(|usage| {
                        div().text_size(px(12.)).child(format!(
                            "流程「{}」指定此来源（{} 个步骤）",
                            usage.workflow_name,
                            usage.step_ids.len()
                        ))
                    })),
            );
        let footer = ui::dialog_footer(
            None,
            vec![
                ui::button("plugin-delete-warn-cancel", "取消")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_overlay(Overlay::PackageUninstall, cx);
                    }))
                    .into_any_element(),
                ui::button("plugin-delete-warn-force", "仍然删除")
                    .text_color(ui::tokens::danger())
                    .border_color(ui::tokens::danger())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_plugin_delete(&plugin_id, cx);
                    }))
                    .into_any_element(),
            ],
        );
        let panel = package_dialog_panel(
            "plugin-delete-warn-panel",
            520.,
            520.,
            header,
            body.into_any_element(),
            footer,
        );
        self.package_dialog_scrim(
            Overlay::PackageUninstall,
            "plugin-delete-warn-backdrop",
            "plugin-delete-warn-enter",
            panel,
            cx,
        )
    }

    pub(crate) fn render_packages_page(&self, cx: &mut Context<Self>) -> Div {
        let catalog = plugins::summaries();
        let mut packages = super::list_packages(&catalog, &self.workbench_state);
        packages.sort_by_key(|overview| overview.package.attention_count() == 0);
        let sub_count = packages
            .iter()
            .filter(|o| o.package.subscription_url.is_some())
            .count();
        let total_dl: usize = packages.iter().map(|o| o.download_plugin_count).sum();
        let total_meta: usize = packages.iter().map(|o| o.meta_plugin_count).sum();
        let total_actions: usize = packages.iter().map(|o| o.action_count).sum();
        let total_flows: usize = packages.iter().map(|o| o.workflow_count).sum();
        let busy = self.package_ui.sync_busy || self.plugin_busy;

        let unhealthy: Vec<_> = plugins::unhealthy_plugins(3)
            .into_iter()
            .filter(|h| !self.dismissed_plugin_warnings.contains(&h.health_key))
            .collect();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .w_full()
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::border_soft())
                    .bg(ui::tokens::raised())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_w(px(200.))
                            .flex_1()
                            .child(ui::icon("package", 20., ui::tokens::accent()))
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
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(format!(
                                                "已安装 {} 个扩展包（{} 个订阅）",
                                                packages.len(),
                                                sub_count
                                            )),
                                    )
                                    .child(crate::workspace::label(format!(
                                        "下载源 {total_dl} · 标签/歌词源 {total_meta} · 动作 {total_actions} · 流程 {total_flows}"
                                    ))),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                ui::icon_button_primary(
                                    "packages-open-import",
                                    "package-plus",
                                    "导入扩展包 / 订阅",
                                    true,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_unified_import(window, cx);
                                })),
                            )
                            .child(
                                Self::bulk_export_button("packages-bulk-export", cx),
                            )
                            .child(
                                ui::icon_button(
                                    "packages-sync-all",
                                    "refresh-cw",
                                    if busy {
                                        "正在检查订阅更新…"
                                    } else {
                                        "检查全部订阅更新"
                                    },
                                )
                                .when(!busy && sub_count > 0, |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| {
                                        this.trigger_sync_all_packages(cx);
                                    }))
                                })
                                .when(busy || sub_count == 0, |d| {
                                    d.opacity(0.35).cursor_default()
                                }),
                            ),
                    ),
            )
            .children(unhealthy.into_iter().enumerate().map(|(wi, health)| {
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
                    .id(("pkg-unhealthy", wi))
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
                                    ("pkg-unhealthy-disable", wi),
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
                                ui::icon_button(("pkg-unhealthy-dismiss", wi), "x", "暂不提醒")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismissed_plugin_warnings.insert(dismiss_id.clone());
                                        cx.notify();
                                    })),
                            ),
                    )
            }))
            .when(packages.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .py(px(16.))
                        .rounded(px(ui::metrics::RADIUS_CARD))
                        .border_1()
                        .border_color(ui::tokens::border_soft())
                        .child(ui::empty_state(
                            "package",
                            "暂无已安装的扩展包",
                            "点击顶栏或右上角「导入扩展包 / 订阅」，支持 .mdpkg、混装 .zip、LX / Lyrico 插件与工作台流程",
                        )),
                )
            })
            .children(
                packages
                    .into_iter()
                    .enumerate()
                    .map(|(i, overview)| self.render_package_card(i, overview, cx)),
            )
    }

    fn render_package_card(
        &self,
        index: usize,
        overview: PackageOverview,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pkg = &overview.package;
        let key = pkg.id.clone();
        let title = pkg.display_name().to_owned();
        let editing = self.plugin_editing_package.as_deref() == Some(key.as_str());
        if editing {
            let save_key = key.clone();
            return div()
                .id(("pkg-card-edit", index))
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
                    ui::icon_button_primary(("pkg-rename-save", index), "check", "保存名称", true)
                        .size(px(32.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = ui::normalize_wrapped_single_line(
                                &this.plugin_package_rename_input,
                                window,
                                cx,
                            );
                            let next = this
                                .plugin_package_rename_input
                                .read(cx)
                                .value()
                                .trim()
                                .to_string();
                            match super::rename_package_unified(&save_key, &next) {
                                Ok(()) => {
                                    this.plugin_editing_package = None;
                                    let msg = if next.is_empty() {
                                        "已恢复默认扩展包名称".into()
                                    } else {
                                        format!("已重命名为「{next}」")
                                    };
                                    this.settings_status = msg.clone();
                                    this.show_toast(&msg, false, cx);
                                }
                                Err(err) => {
                                    this.settings_status = format!("重命名失败：{err:#}");
                                }
                            }
                            cx.notify();
                        })),
                )
                .child(
                    ui::icon_button(("pkg-rename-cancel", index), "x", "取消重命名")
                        .size(px(32.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plugin_editing_package = None;
                            cx.notify();
                        })),
                )
                .into_any_element();
        }

        let mut composition = Vec::new();
        if overview.download_plugin_count > 0 {
            composition.push(format!("{} 下载源", overview.download_plugin_count));
        }
        if overview.meta_plugin_count > 0 {
            composition.push(format!("{} 标签/歌词源", overview.meta_plugin_count));
        }
        if overview.action_count > 0 {
            composition.push(format!("{} 动作", overview.action_count));
        }
        if overview.workflow_count > 0 {
            composition.push(format!("{} 流程", overview.workflow_count));
        }
        if composition.is_empty() {
            composition.push("空扩展包".into());
        }
        let subtitle = format!(
            "{} · v{}{}",
            composition.join(" · "),
            pkg.version,
            pkg.last_error.as_ref().map(|_| " · 更新失败").unwrap_or("")
        );

        let edit_key = key.clone();
        let edit_title = title.clone();
        let nav_key = key.clone();
        let nav_title = title.clone();
        let nav_interval = pkg.interval_hours.to_string();
        let has_sub = pkg.subscription_url.is_some();
        let kind_label = source_kind_label(pkg.source_kind);
        let conflict_count = overview.conflict_count;
        let removed_count = overview.upstream_removed_count;
        let has_error = pkg.last_error.is_some();

        div()
            .id(("pkg-card", index))
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .cursor_pointer()
            .rounded(px(ui::metrics::RADIUS_CARD))
            .border_1()
            .border_color(ui::tokens::border_soft())
            .bg(ui::tokens::raised())
            .hover(|s| s.bg(ui::tokens::subtle()))
            .flex()
            .items_center()
            .gap(px(12.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.plugin_selected_group = Some(nav_key.clone());
                this.package_ui.details_show_advanced = false;
                this.plugin_interval
                    .update(cx, |s, cx| s.set_value(nav_interval.clone(), window, cx));
                this.plugin_package_rename_input
                    .update(cx, |s, cx| s.set_value(nav_title.clone(), window, cx));
                this.navigate_settings(SettingsPage::PluginGroup, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(title),
                            )
                            .child(pill_badge(kind_label, "neutral"))
                            .when(has_sub, |d| d.child(pill_badge("订阅", "accent")))
                            .when(conflict_count > 0, |d| {
                                d.child(pill_badge(format!("{conflict_count} 项冲突"), "warn"))
                            })
                            .when(removed_count > 0, |d| {
                                d.child(pill_badge(format!("{removed_count} 项已下架"), "warn"))
                            })
                            .when(has_error, |d| d.child(pill_badge("更新出错", "danger"))),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(ui::tokens::text_secondary())
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        ui::icon_button(("pkg-rename-btn", index), "pencil", "重命名扩展包")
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
            .into_any_element()
    }

    pub(crate) fn render_package_details_page(&self, cx: &mut Context<Self>) -> Div {
        let key = self.plugin_selected_group.clone().unwrap_or_default();
        let catalog = plugins::summaries();
        let overviews = super::list_packages(&catalog, &self.workbench_state);
        let Some(overview) = overviews.into_iter().find(|o| o.package.id == key) else {
            return div().child(crate::workspace::label("扩展包已卸载或不存在"));
        };
        let pkg = overview.package.clone();
        let pkg_plugins: Vec<_> = catalog
            .plugins
            .into_iter()
            .filter(|p| overview.plugin_ids.contains(&p.id))
            .collect();
        let pkg_actions: Vec<_> = self
            .workbench_state
            .custom_actions
            .iter()
            .filter(|a| overview.action_ids.contains(&a.id))
            .cloned()
            .collect();
        let pkg_workflows: Vec<_> = self
            .workbench_state
            .workflows
            .iter()
            .filter(|w| overview.workflow_ids.contains(&w.id))
            .cloned()
            .collect();

        let has_plugins = !pkg_plugins.is_empty();
        let all_plugins_enabled = has_plugins && pkg_plugins.iter().all(|p| p.enabled);
        let has_sub = pkg.subscription_url.is_some();
        let busy = self.package_ui.sync_busy || self.plugin_busy;

        let rename_key = key.clone();
        let toggle_key = key.clone();
        let sync_key = key.clone();
        let export_key = key.clone();
        let uninstall_key = key.clone();

        let mut basic_rows: Vec<AnyElement> =
            vec![
                ui::row(
                    "显示名称",
                    Some("自定义显示名称，留空恢复默认".into()),
                    div()
                        .w(px((self.workspace_width * 0.4).clamp(150., 300.)))
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w(px(85.)).child(
                            TextInput::new(&self.plugin_package_rename_input).min_h(px(30.)),
                        ))
                        .child(
                            ui::icon_button_primary(
                                "pkg-detail-rename-save",
                                "check",
                                "保存名称",
                                true,
                            )
                            .size(px(30.))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let _ = ui::normalize_wrapped_single_line(
                                        &this.plugin_package_rename_input,
                                        window,
                                        cx,
                                    );
                                    let next = this
                                        .plugin_package_rename_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    match super::rename_package_unified(&rename_key, &next) {
                                        Ok(()) => {
                                            let msg = if next.is_empty() {
                                                "已恢复默认名称".into()
                                            } else {
                                                format!("已重命名为「{next}」")
                                            };
                                            this.settings_status = msg.clone();
                                            this.show_toast(&msg, false, cx);
                                        }
                                        Err(err) => {
                                            this.settings_status = format!("重命名失败：{err:#}");
                                        }
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .into_any_element(),
            ];

        if has_plugins {
            basic_rows.push(
                ui::row(
                    "启用包内插件",
                    Some("能力开关与优先级请在各来源页配置".into()),
                    ui::switch("pkg-detail-plugins-enabled", all_plugins_enabled).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Err(err) = super::set_package_plugins_enabled(
                                &toggle_key,
                                !all_plugins_enabled,
                            ) {
                                this.settings_status = plugins::diagnostic(&err);
                            }
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element(),
            );
        }

        basic_rows.push(
            ui::row(
                "检查更新与导出",
                Some(
                    if has_sub {
                        "可立即拉取订阅新版，或将本包打包导出为 .mdpkg.zip"
                    } else {
                        "本地扩展包可通过重新导入升级，也可打包导出分享（不含敏感凭据）"
                    }
                    .into(),
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(has_sub, |d| {
                        d.child(
                            ui::icon_button(
                                "pkg-detail-sync",
                                "refresh-cw",
                                if busy {
                                    "正在检查更新…"
                                } else {
                                    "立即检查此扩展包更新"
                                },
                            )
                            .when(!busy, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    this.trigger_sync_single_package(sync_key.clone(), false, cx);
                                }))
                            })
                            .when(busy, |b| b.opacity(0.35).cursor_default()),
                        )
                    })
                    .child(
                        ui::icon_button(
                            "pkg-detail-export",
                            "file-output",
                            "导出为 .mdpkg.zip（自动剔除密钥）",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.export_package_zip(&export_key, window, cx);
                            },
                        )),
                    ),
            )
            .into_any_element(),
        );

        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(crate::workspace::heading(pkg.display_name().to_owned()))
                            .child(pill_badge(source_kind_label(pkg.source_kind), "neutral"))
                            .child(pill_badge(format!("v{}", pkg.version), "neutral")),
                    )
                    .when(!pkg.description.is_empty(), |d| {
                        d.child(crate::workspace::label(pkg.description.clone()))
                    }),
            )
            .child(ui::group(Some("一般配置"), basic_rows));

        if !pkg.pending_local_conflicts.is_empty() {
            let force_key = key.clone();
            page = page.child(
                div()
                    .w_full()
                    .p(px(14.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::danger())
                    .bg(theme_rgba(0xd8565612, 0xf0736f1c))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::tokens::danger())
                            .child(format!(
                                "有 {} 项订阅更新因本地修改已跳过",
                                pkg.pending_local_conflicts.len()
                            )),
                    )
                    .children(pkg.pending_local_conflicts.iter().map(|c| {
                        div().text_size(px(12.)).child(format!(
                            "{}：v{} → v{}",
                            c.asset_name, c.installed_version, c.incoming_version
                        ))
                    }))
                    .child(crate::workspace::label(
                        "如需保留本地修改，可在下方对应资产旁点击「脱离扩展包」。",
                    ))
                    .child(
                        div().flex().justify_end().child(
                            ui::primary_button(
                                "pkg-force-overwrite-local",
                                "replace",
                                "强制更新为远端版本",
                            )
                            .when(!busy, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    this.trigger_sync_single_package(force_key.clone(), true, cx);
                                }))
                            }),
                        ),
                    ),
            );
        }

        if let Some(error) = pkg.last_error.clone() {
            page = page.child(
                div()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(ui::metrics::RADIUS_CARD))
                    .border_1()
                    .border_color(ui::tokens::danger())
                    .bg(theme_rgba(0xd8565610, 0xf0736f18))
                    .text_size(px(12.))
                    .text_color(ui::tokens::danger())
                    .child(format!("最近更新错误：{error}")),
            );
        }

        let adv_customized = usize::from(has_sub && (!pkg.auto_update || pkg.interval_hours != 24));
        let adv_summary = if has_sub {
            format!(
                "{} · 每 {} 小时",
                if pkg.auto_update {
                    "自动更新开"
                } else {
                    "自动更新关"
                },
                pkg.interval_hours
            )
        } else {
            "本地包元信息".into()
        };
        let adv_header = ui::advanced_toggle_row(
            "pkg-detail-advanced-toggle",
            "高级配置",
            adv_summary,
            adv_customized,
            pkg.last_error.is_some(),
            self.package_ui.details_show_advanced,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.package_ui.details_show_advanced = !this.package_ui.details_show_advanced;
            cx.notify();
        }));
        let mut adv_body: Vec<AnyElement> = Vec::new();
        if has_sub {
            let auto_key = key.clone();
            let interval_key = key.clone();
            let auto_now = pkg.auto_update;
            let interval_now = pkg.interval_hours;
            adv_body.push(
                ui::row(
                    "自动检查更新",
                    Some("开启后按间隔后台拉取订阅，本地已修改项不会静默覆盖".into()),
                    ui::switch("pkg-detail-auto-update", auto_now).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Err(err) =
                                super::set_package_policy(&auto_key, !auto_now, interval_now)
                            {
                                this.settings_status = plugins::diagnostic(&err);
                            }
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
            );
            adv_body.push(
                ui::row(
                    "更新间隔（小时）",
                    Some("范围 1–8760，默认 24 小时".into()),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(80.))
                                .child(TextInput::new(&self.plugin_interval)),
                        )
                        .child(
                            ui::icon_button("pkg-detail-save-interval", "save", "保存更新间隔")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    match this
                                        .plugin_interval
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .parse::<u64>()
                                    {
                                        Ok(hours) if (1..=8760).contains(&hours) => {
                                            match super::set_package_policy(
                                                &interval_key,
                                                auto_now,
                                                hours,
                                            ) {
                                                Ok(()) => {
                                                    this.settings_status = "已保存更新间隔".into();
                                                    this.show_toast("已保存更新间隔", false, cx);
                                                }
                                                Err(err) => {
                                                    this.settings_status =
                                                        plugins::diagnostic(&err);
                                                }
                                            }
                                        }
                                        _ => {
                                            this.settings_status =
                                                "更新间隔应为 1–8760 小时".into();
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
            );
            if let Some(url) = pkg.subscription_url.clone() {
                adv_body.push(
                    div()
                        .text_size(px(11.5))
                        .text_color(ui::tokens::text_secondary())
                        .child(format!("订阅地址：{url}"))
                        .into_any_element(),
                );
            }
        }
        adv_body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(11.5))
                .text_color(ui::tokens::text_tertiary())
                .child(format!("稳定标识：{}", pkg.id))
                .when(!pkg.author.is_empty(), |d| {
                    d.child(format!("作者：{}", pkg.author))
                })
                .child(format!(
                    "上次检查：{} · 最近更新：{}",
                    format_timestamp(pkg.checked_at),
                    format_timestamp(pkg.updated_at)
                ))
                .into_any_element(),
        );
        page = page.child(ui::advanced_section(
            adv_header,
            self.package_ui.details_show_advanced,
            adv_body,
        ));

        if !pkg_plugins.is_empty() {
            let plugin_rows: Vec<AnyElement> = pkg_plugins
                .into_iter()
                .enumerate()
                .map(|(i, p)| {
                    let is_orphan = pkg.removed_upstream_plugins.contains(&p.id);
                    let orphan_pkg = key.clone();
                    let orphan_id = p.id.clone();
                    let row = self.render_plugin_row(i, p, cx);
                    if is_orphan {
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().child(row))
                            .child(pill_badge("上游已下架", "warn"))
                            .child(
                                ui::icon_button_danger(
                                    ("pkg-orphan-plugin", i),
                                    "trash-2",
                                    "清理已下架插件",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        match super::remove_upstream_orphan_asset(
                                            &orphan_pkg,
                                            ManagedAssetKind::Plugin,
                                            &orphan_id,
                                            &mut this.workbench_state,
                                        ) {
                                            Ok(()) => this.show_toast("已清理下架插件", false, cx),
                                            Err(err) => this.show_toast(
                                                &plugins::diagnostic(&err),
                                                true,
                                                cx,
                                            ),
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .into_any_element()
                    } else {
                        row.into_any_element()
                    }
                })
                .collect();
            page = page.child(ui::group(Some("包内音源插件"), plugin_rows));
        }

        if !pkg_actions.is_empty() {
            let action_rows: Vec<AnyElement> = pkg_actions
                .into_iter()
                .enumerate()
                .map(|(i, action)| {
                    let modified = super::is_action_locally_modified(&pkg, &action);
                    let upstream_removed = pkg
                        .actions
                        .iter()
                        .any(|r| r.id == action.id && r.upstream_removed);
                    let edit_id = action.id.clone();
                    let detach_id = action.id.clone();
                    let orphan_pkg = key.clone();
                    let orphan_id = action.id.clone();
                    let usages = super::analyze_action_delete_usages(
                        std::slice::from_ref(&action.id),
                        &self.workbench_state,
                    );
                    let sub = format!(
                        "v{} · {}{}",
                        action.version,
                        if action.group.is_empty() {
                            "未分组"
                        } else {
                            &action.group
                        },
                        if usages.is_empty() {
                            String::new()
                        } else {
                            format!(" · 被 {} 个流程引用", usages.len())
                        }
                    );
                    ui::row(
                        action.name.clone(),
                        Some(sub),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(modified, |d| d.child(pill_badge("本地已修改", "warn")))
                            .when(upstream_removed, |d| {
                                d.child(pill_badge("上游已下架", "warn"))
                            })
                            .child(
                                ui::icon_button(("pkg-open-action", i), "pencil", "在动作库编辑")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_page(Page::Workbench, cx);
                                        this.workbench_open_action_library(window, cx);
                                        this.workbench_select_action(&edit_id, window, cx);
                                    })),
                            )
                            .child(
                                ui::icon_button(
                                    ("pkg-detach-action", i),
                                    "unlink",
                                    "脱离扩展包，保留为本地动作",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        match super::detach_action_from_package(&detach_id) {
                                            Ok(()) => {
                                                this.show_toast("已转为本地独立动作", false, cx)
                                            }
                                            Err(err) => this.show_toast(
                                                &plugins::diagnostic(&err),
                                                true,
                                                cx,
                                            ),
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .when(upstream_removed, |d| {
                                d.child(
                                    ui::icon_button_danger(
                                        ("pkg-orphan-action", i),
                                        "trash-2",
                                        "清理已下架动作",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            match super::remove_upstream_orphan_asset(
                                                &orphan_pkg,
                                                ManagedAssetKind::Action,
                                                &orphan_id,
                                                &mut this.workbench_state,
                                            ) {
                                                Ok(()) => {
                                                    this.show_toast("已清理下架动作", false, cx)
                                                }
                                                Err(err) => this.show_toast(
                                                    &plugins::diagnostic(&err),
                                                    true,
                                                    cx,
                                                ),
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    )
                    .into_any_element()
                })
                .collect();
            page = page.child(ui::group(Some("包内工作台动作"), action_rows));
        }

        if !pkg_workflows.is_empty() {
            let flow_rows: Vec<AnyElement> = pkg_workflows
                .into_iter()
                .enumerate()
                .map(|(i, flow)| {
                    let modified = super::is_workflow_locally_modified(&pkg, &flow);
                    let upstream_removed = pkg
                        .workflows
                        .iter()
                        .any(|r| r.id == flow.id && r.upstream_removed);
                    let open_id = flow.id.clone();
                    let detach_id = flow.id.clone();
                    let orphan_pkg = key.clone();
                    let orphan_id = flow.id.clone();
                    ui::row(
                        flow.name.clone(),
                        Some(format!("v{} · {} 个步骤", flow.version, flow.steps.len())),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(modified, |d| d.child(pill_badge("本地已修改", "warn")))
                            .when(upstream_removed, |d| {
                                d.child(pill_badge("上游已下架", "warn"))
                            })
                            .child(
                                ui::icon_button(("pkg-open-flow", i), "arrow-up", "前往工作台打开")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_page(Page::Workbench, cx);
                                        this.open_workflow(&open_id, window, cx);
                                    })),
                            )
                            .child(
                                ui::icon_button(
                                    ("pkg-detach-flow", i),
                                    "unlink",
                                    "脱离扩展包，保留为本地流程",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        match super::detach_workflow_from_package(&detach_id) {
                                            Ok(()) => {
                                                this.show_toast("已转为本地独立流程", false, cx)
                                            }
                                            Err(err) => this.show_toast(
                                                &plugins::diagnostic(&err),
                                                true,
                                                cx,
                                            ),
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .when(upstream_removed, |d| {
                                d.child(
                                    ui::icon_button_danger(
                                        ("pkg-orphan-flow", i),
                                        "trash-2",
                                        "清理已下架流程",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            match super::remove_upstream_orphan_asset(
                                                &orphan_pkg,
                                                ManagedAssetKind::Workflow,
                                                &orphan_id,
                                                &mut this.workbench_state,
                                            ) {
                                                Ok(()) => {
                                                    this.show_toast("已清理下架流程", false, cx)
                                                }
                                                Err(err) => this.show_toast(
                                                    &plugins::diagnostic(&err),
                                                    true,
                                                    cx,
                                                ),
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    )
                    .into_any_element()
                })
                .collect();
            page = page.child(ui::group(Some("包内自动流程"), flow_rows));
        }

        page.child(ui::row(
            "卸载整个扩展包",
            Some("联动移除包内插件、动作与流程；若有包外流程引用会先提示保护".into()),
            ui::icon_button_danger("pkg-detail-uninstall", "trash-2", "卸载整个扩展包").on_click(
                cx.listener(move |this, _, _, cx| {
                    this.open_package_uninstall(&uninstall_key, cx);
                }),
            ),
        ))
    }
}
