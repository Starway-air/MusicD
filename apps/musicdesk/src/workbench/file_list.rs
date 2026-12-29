use super::*;

impl WorkFileRows {
    fn group_range(&self, row: usize) -> Option<std::ops::Range<usize>> {
        if row >= self.rows.len() {
            return None;
        }
        let next = self.headers.partition_point(|&start| start <= row);
        let start = self.headers[next.checked_sub(1)?];
        let end = self.headers.get(next).copied().unwrap_or(self.rows.len());
        Some(start..end)
    }

    fn build(
        state: &WorkbenchState,
        sort: WorkbenchAssetSort,
        descending: bool,
        metadata: &HashMap<PathBuf, (u64, u64)>,
        collapsed: &HashSet<String>,
    ) -> Self {
        let mut groups =
            std::collections::BTreeMap::<String, (String, Vec<(&PathBuf, String)>)>::new();
        // Compute only the selected key and its path tie-breaker, once per asset.
        let mut assets: Vec<_> = state.assets.iter().collect();
        let sort_key = |&path: &&PathBuf| {
            let text = match sort {
                WorkbenchAssetSort::Name => path.file_name(),
                WorkbenchAssetSort::Type => path.extension(),
                _ => None,
            }
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
            let number = match sort {
                WorkbenchAssetSort::Size => metadata.get(path).map_or(0, |entry| entry.0),
                WorkbenchAssetSort::Modified => metadata.get(path).map_or(0, |entry| entry.1),
                _ => 0,
            };
            (text, number, path.to_string_lossy().to_lowercase())
        };
        if descending {
            assets.sort_by_cached_key(|path| std::cmp::Reverse(sort_key(path)));
        } else {
            assets.sort_by_cached_key(sort_key);
        }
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
                    .unwrap_or(path)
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
        let mut rows = Vec::with_capacity(groups.len() + state.assets.len());
        let mut visible = Vec::with_capacity(state.assets.len());
        let mut headers = Vec::with_capacity(groups.len());
        for (key, (title, files)) in groups {
            headers.push(rows.len());
            rows.push(WorkbenchDisplayRow::Group(key.clone(), title, files.len()));
            if !collapsed.contains(&key) {
                for (path, label) in files {
                    rows.push(WorkbenchDisplayRow::Asset(visible.len(), label));
                    visible.push(path.clone());
                }
            }
        }
        Self {
            rows,
            visible,
            headers,
        }
    }
}

impl crate::MusicDesk {
    fn toggle_workbench_group(&mut self, key: &str, row: usize) {
        self.scrollers.workbench_motion.hold_group(
            &self.scrollers.workbench,
            row,
            WORKBENCH_GROUP_ROW_HEIGHT,
        );
        if !self.workbench_collapsed_groups.remove(key) {
            self.workbench_collapsed_groups.insert(key.to_owned());
        }
        self.workbench_file_rows = None;
    }

    pub(super) fn work_files_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.workbench_state;
        let files = self
            .workbench_file_rows
            .get_or_insert_with(|| {
                Arc::new(WorkFileRows::build(
                    state,
                    self.workbench_asset_sort,
                    self.workbench_asset_sort_descending,
                    &self.workbench_asset_metadata,
                    &self.workbench_collapsed_groups,
                ))
            })
            .clone();
        let count = files.rows.len();
        let view = cx.entity().downgrade();
        let rows = uniform_list("workbench-assets", count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                let group = files.group_range(range.start);
                let y = -f32::from(ScrollHandleOffsetable::offset(&this.scrollers.workbench).y);
                ui::grouped_rows(
                    range,
                    group,
                    y,
                    WORKBENCH_GROUP_ROW_HEIGHT,
                    |index, pinned| match &files.rows[index] {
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
                                .cursor_pointer()
                                .children(ui::layout_probe(if pinned {
                                    "workbench-sticky-group"
                                } else {
                                    "workbench-folder-row"
                                }))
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
                                .child(ui::icon("folder", 15., ui::tokens::accent()))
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
                                    this.toggle_workbench_group(&key, index);
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        WorkbenchDisplayRow::Asset(asset, display) => {
                            let path = files.visible[*asset].clone();
                            let remove_path = path.clone();
                            let order = files.clone();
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
                                    this.workbench_asset_metadata
                                        .get(&path)
                                        .map(|key| format_workbench_size(key.0))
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
                                        &order.visible,
                                        &path,
                                        event.modifiers().shift,
                                        event.modifiers().control || event.modifiers().platform,
                                        false,
                                    );
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                    },
                )
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(&self.scrollers.workbench);
        ui::list_viewport(
            &self.scrollers.workbench_motion,
            &self.scrollers.workbench_bar,
            &self.scrollers.workbench,
            Some("workbench-assets-viewport"),
            None,
            rows.into_any_element(),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HashMap, HashSet, PathBuf, WorkFileRows, WorkbenchAssetSort, WorkbenchState,
        WorkspaceFolder,
    };

    #[test]
    fn folding_a_directory_keeps_the_manual_header_in_its_own_slot() {
        let state = WorkbenchState {
            assets: (0..32)
                .map(|i| PathBuf::from(format!("Folder/{i}.mp3")))
                .chain((0..10).map(|i| PathBuf::from(format!("other/{i}.mp3"))))
                .collect(),
            folders: vec![WorkspaceFolder {
                path: "Folder".into(),
                monitor: false,
            }],
            ..Default::default()
        };
        let build = |collapsed| {
            WorkFileRows::build(
                &state,
                WorkbenchAssetSort::Name,
                false,
                &HashMap::new(),
                &collapsed,
            )
        };
        let expanded = build(HashSet::new());
        assert_eq!(expanded.group_range(1), Some(0..33));
        assert_eq!(expanded.group_range(33), Some(33..44));
        let folded = build(HashSet::from(["Folder".to_string()]));
        assert_eq!(folded.group_range(0), Some(0..1));
        assert_eq!(folded.group_range(1), Some(1..12));
        assert_eq!(folded.group_range(11), Some(1..12));
        assert_eq!(folded.group_range(12), None);
        assert_eq!(folded.visible.len(), 10);
    }

    #[test]
    fn file_rows_preserve_visible_selection_order_and_nested_groups() {
        let state = WorkbenchState {
            assets: [
                "root/c.wav",
                "root/b.mp3",
                "root/nested/a.wav",
                "root/a.wav",
            ]
            .map(PathBuf::from)
            .to_vec(),
            folders: ["root", "root/nested"]
                .map(|path| WorkspaceFolder {
                    path: path.into(),
                    monitor: false,
                })
                .to_vec(),
            ..Default::default()
        };
        let meta = HashMap::from([
            (state.assets[0].clone(), (30, 1)),
            (state.assets[1].clone(), (10, 3)),
            (state.assets[3].clone(), (20, 2)),
        ]);
        let collapsed = HashSet::from(["root/nested".to_owned()]);
        for (sort, descending, expected) in [
            (WorkbenchAssetSort::Size, false, [1, 3, 0]),
            (WorkbenchAssetSort::Modified, false, [0, 3, 1]),
            (WorkbenchAssetSort::Type, false, [1, 3, 0]),
            (WorkbenchAssetSort::Name, true, [0, 1, 3]),
            (WorkbenchAssetSort::Path, false, [3, 1, 0]),
        ] {
            let files = WorkFileRows::build(&state, sort, descending, &meta, &collapsed);
            assert_eq!(files.visible, expected.map(|i| state.assets[i].clone()));
            assert_eq!(files.headers, [0, 4]);
        }
        let files = WorkFileRows::build(
            &state,
            WorkbenchAssetSort::Size,
            true,
            &meta,
            &HashSet::new(),
        );
        assert_eq!(files.visible.last(), Some(&state.assets[2]));
    }
}
