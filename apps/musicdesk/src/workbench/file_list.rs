use super::*;

impl crate::MusicDesk {
    pub(super) fn work_files_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.workbench_state;
        let mut groups =
            std::collections::BTreeMap::<String, (String, Vec<(PathBuf, String)>)>::new();
        let asset_keys = state
            .assets
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .map(|value| value.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let extension = path
                    .extension()
                    .map(|value| value.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let (size, modified) = self
                    .workbench_asset_metadata
                    .get(path)
                    .copied()
                    .unwrap_or_default();
                (path.clone(), (name, extension, size, modified))
            })
            .collect::<HashMap<_, _>>();
        let mut assets = state.assets.clone();
        assets.sort_by(|left, right| {
            let left_key = &asset_keys[left];
            let right_key = &asset_keys[right];
            let primary = match self.workbench_asset_sort {
                WorkbenchAssetSort::Name => left_key.0.cmp(&right_key.0),
                WorkbenchAssetSort::Type => left_key.1.cmp(&right_key.1),
                WorkbenchAssetSort::Size => left_key.2.cmp(&right_key.2),
                WorkbenchAssetSort::Modified => left_key.3.cmp(&right_key.3),
                WorkbenchAssetSort::Path => std::cmp::Ordering::Equal,
            };
            let ordering = primary.then_with(|| {
                left.to_string_lossy()
                    .to_lowercase()
                    .cmp(&right.to_string_lossy().to_lowercase())
            });
            if self.workbench_asset_sort_descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
        for path in assets {
            let root = state
                .folders
                .iter()
                .filter(|folder| path.starts_with(&folder.path))
                .max_by_key(|folder| folder.path.components().count())
                .map(|folder| folder.path.clone());
            let (key, title, display) = if let Some(root) = root {
                let key = root.to_string_lossy().into_owned();
                let title = root
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| key.clone());
                let display = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                (key, title, display)
            } else {
                (
                    "__manual__".to_string(),
                    "手动导入".to_string(),
                    path.display().to_string(),
                )
            };
            groups
                .entry(key)
                .or_insert_with(|| (title, Vec::new()))
                .1
                .push((path, display));
        }
        let mut display_rows = Vec::new();
        for (key, (title, files)) in groups {
            display_rows.push(WorkbenchDisplayRow::Group(key.clone(), title, files.len()));
            if !self.workbench_collapsed_groups.contains(&key) {
                display_rows.extend(
                    files
                        .into_iter()
                        .map(|(path, label)| WorkbenchDisplayRow::Asset(path, label)),
                );
            }
        }
        let visible_paths: Arc<Vec<PathBuf>> = Arc::new(
            display_rows
                .iter()
                .filter_map(|row| match row {
                    WorkbenchDisplayRow::Asset(path, _) => Some(path.clone()),
                    _ => None,
                })
                .collect(),
        );
        let count = display_rows.len();
        let scroll_y = -f32::from(ScrollHandleOffsetable::offset(&self.scrollers.workbench).y);
        let sticky_overlay: Option<AnyElement> = sticky_workbench_group(&display_rows, scroll_y)
            .map(|(key, title, group_count, offset_y)| {
                let collapsed = self.workbench_collapsed_groups.contains(&key);
                let toggle_key = key.clone();
                let monitor_target = state
                    .folders
                    .iter()
                    .find(|folder| folder.path.to_string_lossy() == key)
                    .map(|folder| (folder.path.clone(), folder.monitor));
                div()
                    .id("workbench-sticky-group")
                    .children(ui::layout_probe("workbench-sticky-group"))
                    .absolute()
                    .top(px(offset_y))
                    .left_0()
                    .right_0()
                    .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(crate::workspace::line())
                    .bg(ui::tokens::subtle())
                    .child(ui::icon(
                        if collapsed {
                            "chevron-right"
                        } else {
                            "arrow-down"
                        },
                        14.,
                        ui::tokens::text_tertiary(),
                    ))
                    .child(ui::icon("folder", 15., theme_color(0x6886a8, 0xa5bfdc)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .when_some(monitor_target, |d, (folder_path, monitoring)| {
                        d.child(
                            ui::icon_button_active(
                                "workbench-sticky-monitor-toggle",
                                "eye",
                                if monitoring {
                                    "正在监视此目录（点击关闭）"
                                } else {
                                    "开启目录监视（新增音频自动入列并触发）"
                                },
                                monitoring,
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.workbench_toggle_folder_monitor(&folder_path, cx);
                                },
                            )),
                        )
                    })
                    .child(label(format!("{} 项", group_count)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.workbench_collapsed_groups.remove(&toggle_key) {
                                this.workbench_collapsed_groups.insert(toggle_key.clone());
                            }
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            });
        let view = cx.entity().downgrade();
        let rows = uniform_list("workbench-assets", count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .map(|index| match &display_rows[index] {
                        WorkbenchDisplayRow::Group(key, title, group_count) => {
                            let key = key.clone();
                            let collapsed = this.workbench_collapsed_groups.contains(&key);
                            let monitor_target = this
                                .workbench_state
                                .folders
                                .iter()
                                .find(|folder| folder.path.to_string_lossy() == key)
                                .map(|folder| (folder.path.clone(), folder.monitor));
                            div()
                                .id(("workbench-group", index))
                                .children(ui::layout_probe("workbench-folder-row"))
                                .w_full()
                                .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                                .px(px(14.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .border_b_1()
                                .border_color(crate::workspace::line())
                                .child(ui::icon(
                                    if collapsed {
                                        "chevron-right"
                                    } else {
                                        "arrow-down"
                                    },
                                    14.,
                                    crate::workspace::muted(),
                                ))
                                .child(ui::icon("folder", 15., theme_color(0x6886a8, 0xa5bfdc)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title.clone()),
                                )
                                .when_some(monitor_target, |d, (folder_path, monitoring)| {
                                    d.child(
                                        ui::icon_button_active(
                                            ("workbench-group-monitor", index),
                                            "eye",
                                            if monitoring {
                                                "正在监视此目录（点击关闭）"
                                            } else {
                                                "开启目录监视（新增音频自动入列并触发）"
                                            },
                                            monitoring,
                                        )
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.workbench_toggle_folder_monitor(
                                                    &folder_path,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                })
                                .child(label(format!("{} 项", group_count)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.workbench_collapsed_groups.remove(&key) {
                                        this.workbench_collapsed_groups.insert(key.clone());
                                    }
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        WorkbenchDisplayRow::Asset(path, display) => {
                            let path = path.clone();
                            let remove_path = path.clone();
                            let visible = visible_paths.clone();
                            let shown = display.clone();
                            let selected = this.workbench_selected_assets.contains(&path);
                            let file_name = path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| shown.clone());
                            div()
                                .id(("workbench-asset", index))
                                .children(ui::layout_probe("workbench-grouped-asset"))
                                .w_full()
                                .h(px(WORKBENCH_GROUP_ROW_HEIGHT))
                                .pl(px(42.))
                                .pr(px(14.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(ui::metrics::RADIUS_CONTROL))
                                .when(selected, |d| d.bg(ui::tokens::accent_soft()))
                                .hover(|style| style.bg(ui::tokens::subtle()))
                                .child(ui::icon(
                                    if is_workspace_file(&path)
                                        && !crate::domain::supported_audio_path(&path)
                                    {
                                        "audio-lines"
                                    } else {
                                        "file-audio"
                                    },
                                    15.,
                                    ui::tokens::text_tertiary(),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .children(ui::layout_probe(
                                            "workbench-grouped-asset-content",
                                        ))
                                        .child(
                                            div()
                                                .text_ellipsis()
                                                .text_size(px(13.))
                                                .line_height(px(18.))
                                                .child(file_name.clone()),
                                        )
                                        .when(shown != file_name, |d| {
                                            d.child(
                                                div()
                                                    .text_ellipsis()
                                                    .text_size(px(11.))
                                                    .line_height(px(15.))
                                                    .text_color(ui::tokens::text_tertiary())
                                                    .child(shown),
                                            )
                                        }),
                                )
                                .child(label(
                                    path.extension()
                                        .map(|value| value.to_string_lossy().to_uppercase())
                                        .unwrap_or_else(|| "文件".into()),
                                ))
                                .child(label(
                                    asset_keys
                                        .get(&path)
                                        .map(|key| format_workbench_size(key.2))
                                        .unwrap_or_else(|| "大小未知".into()),
                                ))
                                .child(
                                    ui::icon_button(
                                        ("workbench-remove-asset", index),
                                        "x",
                                        "从工作台移除",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.workbench_remove_asset_path(&remove_path, cx)
                                        },
                                    )),
                                )
                                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                    crate::selection::select(
                                        &mut this.workbench_selected_assets,
                                        &mut this.workbench_selection_anchor,
                                        &visible,
                                        &path,
                                        event.modifiers().shift,
                                        event.modifiers().control || event.modifiers().platform,
                                        false,
                                    );
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(self.scrollers.workbench.clone());
        ui::list_viewport(
            &self.scrollers.workbench_motion,
            &self.scrollers.workbench_bar,
            &self.scrollers.workbench,
            Some("workbench-assets-viewport"),
            sticky_overlay,
            rows.into_any_element(),
        )
        .into_any_element()
    }
}
