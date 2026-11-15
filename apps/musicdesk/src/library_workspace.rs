//! Library views share selection, commands and virtualized cover loading.
use crate::workspace::{MatchScope, label, line, muted, surface};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::{
    StyledExt,
    input::TextInput,
    scroll::{ScrollHandleOffsetable, ScrollbarAxis},
};
use std::path::PathBuf;

const LIBRARY_GROUP_ROW_HEIGHT: f32 = 80.;

#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub(crate) struct LibraryCommand {
    pub path: PathBuf,
    pub command: usize,
}

#[derive(Clone)]
pub(crate) struct LibraryMenu {
    pub path: PathBuf,
    pub position: Point<Pixels>,
    pub selected: usize,
}

#[derive(Clone)]
enum LibraryDisplayRow {
    Folder(PathBuf, usize),
    Tracks(Vec<usize>),
}

#[derive(Clone, Debug, PartialEq)]
struct StickyLibraryFolder {
    path: PathBuf,
    count: usize,
    offset_y: f32,
}

fn sticky_library_folder(rows: &[LibraryDisplayRow], scroll_y: f32) -> Option<StickyLibraryFolder> {
    let top_row = (scroll_y.max(0.) / LIBRARY_GROUP_ROW_HEIGHT).floor() as usize;
    let current_index = if matches!(rows.get(top_row), Some(LibraryDisplayRow::Folder(_, _))) {
        top_row
    } else {
        rows[..top_row.min(rows.len())]
            .iter()
            .rposition(|row| matches!(row, LibraryDisplayRow::Folder(_, _)))?
    };
    let LibraryDisplayRow::Folder(path, count) = &rows[current_index] else {
        return None;
    };
    let next_folder_top =
        rows.iter()
            .enumerate()
            .skip(current_index + 1)
            .find_map(|(index, row)| {
                matches!(row, LibraryDisplayRow::Folder(_, _))
                    .then_some(index as f32 * LIBRARY_GROUP_ROW_HEIGHT)
            });
    let offset_y = next_folder_top
        .map(|top| (top - scroll_y - LIBRARY_GROUP_ROW_HEIGHT).clamp(-LIBRARY_GROUP_ROW_HEIGHT, 0.))
        .unwrap_or(0.);
    Some(StickyLibraryFolder {
        path: path.clone(),
        count: *count,
        offset_y,
    })
}

fn timestamp(millis: u64) -> String {
    if millis == 0 {
        return "—".into();
    }
    chrono::DateTime::from_timestamp_millis(millis as i64)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y/%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}
/// Returns a stable column count and card width for the actual content viewport.
fn grid_geometry(width: f32, height: f32) -> (usize, f32) {
    let available = (width - 64.).max(180.);
    let columns = (((available + 16.) / 196.).floor() as usize).clamp(1, 16);
    (
        columns,
        ((available - (columns - 1) as f32 * 16.) / columns as f32)
            .min((height - 306.).clamp(180., 260.)),
    )
}

impl MusicDesk {
    pub(crate) fn library_indices(&self, cx: &App) -> Vec<usize> {
        let query = self.library_filter.read(cx).value().to_lowercase();
        // The trigram index decides membership once it is ready for this query;
        // until then (or for small libraries) fall back to the substring scan.
        let indexed = self
            .library_filter_paths
            .as_ref()
            .filter(|(text, _)| *text == query.trim())
            .map(|(_, paths)| paths);
        let mut indices: Vec<_> = self
            .library_tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                if let Some(paths) = indexed {
                    return paths.contains(&t.path);
                }
                query.is_empty()
                    || format!(
                        "{} {} {} {}",
                        t.metadata.title,
                        t.metadata.artist,
                        t.metadata.album,
                        t.path.display()
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .map(|(i, _)| i)
            .collect();
        library::sort_indices(
            &self.library_tracks,
            &mut indices,
            self.settings.library_sort,
            self.settings.library_sort_descending,
        );
        if self.settings.library_group_by_folder {
            indices.sort_by(|left, right| {
                self.library_tracks[*left]
                    .path
                    .parent()
                    .cmp(&self.library_tracks[*right].path.parent())
            });
        }
        indices
    }
    /// Keeps the FTS-backed filter set in sync with the filter input.
    ///
    /// Small libraries stay on the cheap in-memory substring scan; bigger ones
    /// query the SQLite trigram index off the UI thread.
    pub(crate) fn refresh_library_filter(&mut self, cx: &mut Context<Self>) {
        let query = self.library_filter.read(cx).value().trim().to_lowercase();
        if query.is_empty() || self.library_tracks.len() < 200 {
            self.library_filter_paths = None;
            return;
        }
        let Some(index) = self.library_index.clone() else {
            self.library_filter_paths = None;
            return;
        };
        let lookup = query.clone();
        let task = cx.background_executor().spawn(async move {
            let index = index.lock().ok()?;
            index.search(&lookup, 5000).ok()
        });
        cx.spawn(async move |this, cx| {
            let Some(rows) = task.await else {
                return;
            };
            let paths: std::collections::HashSet<_> =
                rows.into_iter().map(|row| row.path).collect();
            let _ = this.update(cx, |this, cx| {
                let current = this.library_filter.read(cx).value().trim().to_lowercase();
                if current != query {
                    return;
                }
                this.library_filter_paths = Some((query.clone(), paths));
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn select_all_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable;
        if self.page == Page::Workbench {
            use gpui::Focusable;
            if self
                .workbench_name_input
                .focus_handle(cx)
                .contains_focused(window, cx)
                || self
                    .workbench_parallelism_input
                    .focus_handle(cx)
                    .contains_focused(window, cx)
                || self
                    .workbench_parameter_input
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            {
                return;
            }
            self.workbench_selected_assets = self.workbench_state.assets.iter().cloned().collect();
            cx.notify();
            return;
        }
        if self.page != Page::Library
            || self.editor_open
            || self.lyric_editor_open
            || self.matching_busy
            || self
                .library_filter
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            return;
        }
        self.selected_paths = self
            .library_indices(cx)
            .into_iter()
            .map(|i| self.library_tracks[i].path.clone())
            .collect();
        cx.notify();
    }
    pub(crate) fn library_command(
        &mut self,
        action: &LibraryCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self
            .library_tracks
            .iter()
            .find(|t| t.path == action.path)
            .cloned()
        else {
            return;
        };
        if action.command >= 5 {
            let path = track.path;
            let reveal = action.command == 6;
            let task = self.runtime.spawn_blocking(move || {
                if reveal {
                    file_actions::reveal(&path)
                } else {
                    file_actions::open(&path)
                }
            });
            cx.spawn(async move |this, cx| {
                let result = task.await.unwrap_or_else(|e| Err(e.into()));
                let _ = this.update(cx, |this, cx| {
                    if let Err(e) = result {
                        this.show_toast(&format!("无法打开：{e}"), true, cx);
                    }
                });
            })
            .detach();
            return;
        }
        if self.matching_busy || !track.writable {
            return;
        }
        if action.command == 4 {
            if !self.selected_paths.contains(&track.path) {
                self.selected_paths.clear();
                self.selected_paths.insert(track.path.clone());
            }
            let tracks = self
                .library_tracks
                .iter()
                .filter(|t| t.writable && self.selected_paths.contains(&t.path))
                .cloned()
                .collect();
            self.run_auto_match(tracks, false, cx);
            return;
        }
        self.selected_paths.clear();
        self.selected_paths.insert(track.path.clone());
        self.open_library_editor(true, window, cx);
        match action.command {
            1 => self.open_match_picker(MatchScope::Configured, cx),
            2 => self.open_match_picker(MatchScope::Single(3), cx),
            3 => self.open_match_picker(MatchScope::Single(8), cx),
            _ => {}
        }
    }
    fn library_item(
        &mut self,
        index: usize,
        order: Arc<Vec<PathBuf>>,
        card_width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let track = self.library_tracks[index].clone();
        let selected = self.selected_paths.contains(&track.path);
        let path = track.path.clone();

        let right_path = path.clone();
        let title = if track.metadata.title.is_empty() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            track.metadata.title.clone()
        };
        let artist = if track.metadata.artist.is_empty() {
            "未知歌手".into()
        } else {
            track.metadata.artist.clone()
        };
        let album = if track.metadata.album.is_empty() {
            "未知专辑".into()
        } else {
            track.metadata.album.clone()
        };
        let format = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        let details = format!("{title}\n{artist}\n{album}");
        let width = card_width.unwrap_or(60.);
        let cover = self.thumbnail_at(
            format!("local:{}:{}", path.display(), track.modified_time),
            Some(path.clone()),
            None,
            if card_width.is_some() {
                width - 20.
            } else {
                42.
            },
            cx,
        );
        let mut item = div()
            .id(("library-track", index))
            .relative()
            .min_w_0()
            .overflow_hidden()
            .cursor_pointer()
            .border_1()
            .border_color(if selected { rgb(0x3a85f7) } else { line() })
            .bg(if selected {
                theme_color(0xf0f5fd, 0x252e3a)
            } else {
                theme_color(0xffffff, 0x222326)
            })
            .hover(|s| s.bg(surface()));
        if card_width.is_some() {
            item = item
                .w(px(width))
                .h(px(width + 100.))
                .p(px(9.))
                .rounded(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(cover)
                .child(
                    div()
                        .h(px(36.))
                        .flex_none()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .child(title),
                )
                .child(label(artist).w_full().truncate())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap_2()
                        .child(label(album).flex_1().min_w_0().truncate())
                        .child(label(format).flex_none()),
                );
        } else {
            item = item
                .h(px(64.))
                .w_full()
                .px_3()
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap_3()
                .child(cover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().truncate().child(title))
                        .child(label(format!("{artist} · {album}")).truncate()),
                )
                .when(self.workspace_width >= 680., |d| {
                    d.child(
                        label(format!(
                            "{}:{:02}",
                            track.duration_seconds / 60,
                            track.duration_seconds % 60
                        ))
                        .w(px(48.))
                        .flex_none(),
                    )
                })
                .when(self.workspace_width >= 780., |d| {
                    d.child(
                        label(timestamp(track.modified_time))
                            .w(px(118.))
                            .flex_none(),
                    )
                })
                .when(self.workspace_width >= 960., |d| {
                    d.child(label(timestamp(track.created_time)).w(px(118.)).flex_none())
                })
                .child(label(format).w(px(48.)).flex_none());
        }
        item.children(
            (index == 0)
                .then(|| ui::layout_probe("library-item"))
                .flatten(),
        )
        .children(
            self.settings
                .library_group_by_folder
                .then(|| ui::layout_probe("library-grouped-track"))
                .flatten(),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.focus_handle.focus(window);
                if !this.matching_busy && !this.selected_paths.contains(&right_path) {
                    this.selected_paths.clear();
                    this.selected_paths.insert(right_path.clone());
                }
                this.library_menu = Some(LibraryMenu {
                    path: right_path.clone(),
                    position: event.position,
                    selected: 0,
                });
                cx.notify();
            }),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.focus_handle.focus(window);
            if this.matching_busy {
                return;
            }
            if event.click_count() == 2
                && !this.library_batch
                && !event.modifiers().shift
                && !event.modifiers().control
                && !event.modifiers().platform
                && !event.modifiers().alt
            {
                let command = usize::from(this.settings.library_double_click_matches);
                this.library_command(
                    &LibraryCommand {
                        path: path.clone(),
                        command,
                    },
                    window,
                    cx,
                );
            } else {
                selection::select(
                    &mut this.selected_paths,
                    &mut this.selection_anchor,
                    &order,
                    &path,
                    event.modifiers().shift,
                    event.modifiers().control || event.modifiers().platform,
                    this.library_batch,
                );
                cx.notify();
            }
        }))
        .tooltip(move |_, cx| {
            cx.new(|_| gpui_component::tooltip::Tooltip::new(details.clone()))
                .into()
        })
        .into_any_element()
    }
    fn library_menu_items(&self) -> Vec<(usize, &'static str, &'static str)> {
        let Some(menu) = &self.library_menu else {
            return Vec::new();
        };
        let writable = self
            .library_tracks
            .iter()
            .any(|t| t.path == menu.path && t.writable)
            && !self.matching_busy;
        let mut items = Vec::new();
        if writable {
            if self.selected_paths.len() <= 1 {
                items.extend([
                    (0, "square-pen", "编辑标签"),
                    (1, "scan-search", "按设置匹配标签…"),
                    (2, "music-2", "匹配歌词…"),
                    (3, "image", "匹配封面…"),
                ]);
            }
            items.push((4, "refresh-cw", "自动匹配所选歌曲"));
        }
        items.extend([
            (5, "file-audio", "打开文件"),
            (6, "folder-open", "在文件夹中显示"),
        ]);
        items
    }
    pub(crate) fn library_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Library || self.editor_open {
            self.library_menu = None;
            return;
        }
        let items = self.library_menu_items();
        let Some(menu) = self.library_menu.as_mut() else {
            return;
        };
        match event.keystroke.key.as_str() {
            "down" => menu.selected = (menu.selected + 1) % items.len(),
            "up" => menu.selected = (menu.selected + items.len() - 1) % items.len(),
            "enter" => {
                let action = LibraryCommand {
                    path: menu.path.clone(),
                    command: items[menu.selected.min(items.len() - 1)].0,
                };
                self.library_menu = None;
                self.library_command(&action, window, cx);
            }
            "escape" => self.library_menu = None,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(crate) fn render_library_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.page != Page::Library || self.editor_open {
            return None;
        }
        let state = self.library_menu.clone()?;
        let path = state.path;
        let items = self.library_menu_items();
        let menu = div()
            .id("library-context-menu")
            .relative()
            .children(ui::layout_probe("library-context-menu"))
            .w(px(228.))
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
                this.library_menu = None;
                cx.notify();
            }))
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(index, (command, icon, text))| {
                        let action = LibraryCommand {
                            path: path.clone(),
                            command,
                        };
                        div()
                            .when(command == 5 && index > 0, |d| {
                                d.child(div().mx(px(13.)).my(px(5.)).h(px(1.)).bg(line()))
                            })
                            .child(
                                div()
                                    .id(("library-context-action", command))
                                    .h(px(32.))
                                    .mx(px(5.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .rounded(px(ui::metrics::RADIUS_CONTROL))
                                    .cursor_pointer()
                                    .text_size(px(13.))
                                    .when(state.selected == index, |d| d.bg(ui::tokens::subtle()))
                                    .hover(|d| d.bg(ui::tokens::inset()))
                                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                        if let Some(menu) = this.library_menu.as_mut()
                                            && menu.selected != index
                                        {
                                            menu.selected = index;
                                            cx.notify();
                                        }
                                    }))
                                    .child(ui::icon(icon, 16., ui::tokens::text_secondary()))
                                    .child(text)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.library_menu = None;
                                        this.library_command(&action, window, cx);
                                        cx.notify();
                                    })),
                            )
                    }),
            );
        Some(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(state.position)
                    .child(menu),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
    pub(crate) fn render_library(&self, cx: &mut Context<Self>, _: Rgba, _: Rgba) -> Div {
        if self.lyric_editor_open {
            return self.render_lyric_editor(cx);
        }
        if self.editor_open {
            return self.render_tag_workspace(cx);
        }
        let indices = self.library_indices(cx);
        let count = indices.len();
        let order = Arc::new(
            indices
                .iter()
                .map(|i| self.library_tracks[*i].path.clone())
                .collect::<Vec<_>>(),
        );
        let grouped = self.settings.library_group_by_folder;
        let grid = self.settings.library_grid && !grouped;
        let (columns, card_width) = if grid {
            grid_geometry(self.workspace_width, self.workspace_height)
        } else {
            (1, 0.)
        };
        let display_rows = if grouped {
            let mut groups = std::collections::BTreeMap::<PathBuf, Vec<usize>>::new();
            for index in &indices {
                let folder = self.library_tracks[*index]
                    .path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new(""))
                    .to_path_buf();
                groups.entry(folder).or_default().push(*index);
            }
            let mut rows = Vec::new();
            for (folder, tracks) in groups {
                rows.push(LibraryDisplayRow::Folder(folder.clone(), tracks.len()));
                if !self.library_collapsed_folders.contains(&folder) {
                    rows.extend(
                        tracks
                            .into_iter()
                            .map(|index| LibraryDisplayRow::Tracks(vec![index])),
                    );
                }
            }
            rows
        } else {
            indices
                .chunks(columns)
                .map(|chunk| LibraryDisplayRow::Tracks(chunk.to_vec()))
                .collect()
        };
        let row_count = display_rows.len();
        let scroll_y = -f32::from(ScrollHandleOffsetable::offset(&self.scrollers.library).y);
        let sticky_folder = grouped
            .then(|| sticky_library_folder(&display_rows, scroll_y))
            .flatten();
        let view = cx.entity().downgrade();
        let list = uniform_list("library-tracks", row_count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                range
                    .map(|row| match &display_rows[row] {
                        LibraryDisplayRow::Folder(folder, folder_count) => {
                            let path = folder.clone();
                            let collapsed = this.library_collapsed_folders.contains(folder);
                            let name = folder
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| folder.display().to_string());
                            div()
                                .id(("library-folder-group", row))
                                .w_full()
                                .h(px(if grouped {
                                    LIBRARY_GROUP_ROW_HEIGHT
                                } else {
                                    68.
                                }))
                                .px(px(24.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .border_b_1()
                                .border_color(line())
                                .child(ui::icon(
                                    if collapsed {
                                        "chevron-right"
                                    } else {
                                        "arrow-down"
                                    },
                                    14.,
                                    muted(),
                                ))
                                .child(ui::icon("folder", 16., theme_color(0x6886a8, 0xa5bfdc)))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name),
                                )
                                .child(label(format!("{} 首", folder_count)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.library_collapsed_folders.remove(&path) {
                                        this.library_collapsed_folders.insert(path.clone());
                                    }
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        LibraryDisplayRow::Tracks(row_tracks) => {
                            let mut line = div()
                                .w_full()
                                .pl(px(if grouped { 52. } else { 24. }))
                                .pr(px(24.))
                                .pb(px(if grid { 16. } else { 4. }))
                                .h(px(if grid {
                                    card_width + 116.
                                } else if grouped {
                                    LIBRARY_GROUP_ROW_HEIGHT
                                } else {
                                    68.
                                }))
                                .flex()
                                .gap(px(16.))
                                .when(grouped, |d| d.items_center())
                                .when(grid, |d| d.justify_center());
                            for index in row_tracks {
                                line = line.child(this.library_item(
                                    *index,
                                    order.clone(),
                                    grid.then_some(card_width),
                                    cx,
                                ));
                            }
                            if grid {
                                for _ in row_tracks.len()..columns {
                                    line = line.child(div().w(px(card_width)).flex_none());
                                }
                            }
                            line.into_any_element()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
        })
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
        .size_full()
        .track_scroll(self.scrollers.library.clone());
        let sticky_overlay: Option<AnyElement> = sticky_folder.map(|sticky| {
            let collapsed = self.library_collapsed_folders.contains(&sticky.path);
            let toggle_folder = sticky.path.clone();
            let name = sticky
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| sticky.path.display().to_string());
            div()
                .id("library-sticky-folder-group")
                .children(ui::layout_probe("library-sticky-folder-group"))
                .absolute()
                .top(px(sticky.offset_y))
                .left_0()
                .right_0()
                .h(px(LIBRARY_GROUP_ROW_HEIGHT))
                .px(px(24.))
                .flex()
                .items_center()
                .gap(px(8.))
                .border_b_1()
                .border_color(line())
                .bg(theme_color(0xf7f8fa, 0x242528))
                .child(ui::icon(
                    if collapsed {
                        "chevron-right"
                    } else {
                        "arrow-down"
                    },
                    14.,
                    muted(),
                ))
                .child(ui::icon("folder", 16., theme_color(0x6886a8, 0xa5bfdc)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(label(format!("{} 首", sticky.count)))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.library_collapsed_folders.remove(&toggle_folder) {
                            this.library_collapsed_folders.insert(toggle_folder.clone());
                        }
                        cx.notify();
                    }),
                )
                .into_any_element()
        });
        let list = ui::list_viewport(
            &self.scrollers.library_motion,
            &self.scrollers.library_bar,
            &self.scrollers.library,
            Some("library-list"),
            sticky_overlay,
            list.into_any_element(),
        );
        let header_actions: Vec<AnyElement> = vec![
            ui::icon_button("manage-library-folders", "settings-2", "管理音乐文件夹")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_overlay(crate::overlays::Overlay::LibraryFolders, cx);
                    cx.notify();
                }))
                .into_any_element(),
            ui::icon_button("rescan-library", "refresh-cw", "重新扫描")
                .when(self.library_busy, |d| d.opacity(0.35))
                .on_click(cx.listener(|this, _, _, cx| this.scan_library(cx)))
                .into_any_element(),
        ];
        div()
            .size_full()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::page_header(
                "让收藏井然有序",
                Some(if self.settings.library_folders.len() == 1 {
                    self.settings.library_folders[0].path.display().to_string()
                } else if self.settings.library_folders.is_empty() {
                    "导入音乐，整理标签与歌词".into()
                } else {
                    format!("{} 个音乐文件夹", self.settings.library_folders.len())
                }),
                header_actions,
            ))
            .child(
                div()
                    .px(px(ui::metrics::GUTTER))
                    .pb(px(12.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex_basis(px(340.))
                                    .max_w(px(420.))
                                    .min_w(px(150.))
                                    .child(
                                        TextInput::new(&self.library_filter)
                                            .h(px(34.))
                                            .prefix(ui::icon("search", 15., muted())),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(
                                ui::control_track()
                                    .child(
                                        ui::toggle_button(
                                            "library-group-folders",
                                            "blocks",
                                            if self.settings.library_group_by_folder {
                                                "取消按文件夹分组"
                                            } else {
                                                "按文件夹分组"
                                            },
                                            self.settings.library_group_by_folder,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.settings.library_group_by_folder =
                                                    !this.settings.library_group_by_folder;
                                                this.library_collapsed_folders.clear();
                                                this.persist_preferences(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        ui::toggle_button(
                                            "library-batch",
                                            if self.library_batch {
                                                "x"
                                            } else {
                                                "list-checks"
                                            },
                                            if self.library_batch {
                                                "退出批量管理"
                                            } else {
                                                "批量管理 · Ctrl+A 全选"
                                            },
                                            self.library_batch,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.library_batch = !this.library_batch;
                                                this.focus_handle.focus(window);
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(self.library_sort_menu()),
                            )
                            .child(
                                ui::control_track().children(
                                    [
                                        (true, "layout-grid", "宫格视图"),
                                        (false, "list", "列表视图"),
                                    ]
                                    .into_iter()
                                    .map(|(on, glyph, tip)| {
                                        ui::toggle_button(
                                            if on {
                                                "library-grid"
                                            } else {
                                                "library-list-view"
                                            },
                                            glyph,
                                            tip,
                                            grid == on,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.settings.library_grid = on;
                                                this.scrollers
                                                    .library
                                                    .scroll_to_item(0, ScrollStrategy::Top);
                                                this.persist_preferences(cx);
                                            }),
                                        )
                                    }),
                                ),
                            ),
                    )
                    .when(!self.watch_report.is_empty() && !self.matching_busy, |d| {
                        d.child(
                            div().h(px(44.)).flex_none().overflow_hidden().child(
                                div()
                                    .id("library-match-report")
                                    .child(label(self.watch_report.clone()))
                                    .scrollable(ScrollbarAxis::Vertical),
                            ),
                        )
                    }),
            )
            .when(!grid && count > 0, |d| {
                d.child(
                    div()
                        .px(px(ui::metrics::GUTTER))
                        .pb(px(8.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(label("歌曲 / 歌手 / 专辑").flex_1().min_w_0())
                        .when(self.workspace_width >= 680., |d| {
                            d.child(label("时长").w(px(48.)).flex_none())
                        })
                        .when(self.workspace_width >= 780., |d| {
                            d.child(label("修改时间").w(px(118.)).flex_none())
                        })
                        .when(self.workspace_width >= 960., |d| {
                            d.child(label("创建时间").w(px(118.)).flex_none())
                        })
                        .child(label("格式").w(px(48.)).flex_none()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(count > 0, |d| d.child(list))
                    .when(count == 0, |d| {
                        d.child(workspace::empty(
                            "library",
                            "这里还没有歌曲",
                            "导入文件夹，或调整筛选条件",
                        ))
                    }),
            )
            .child(self.library_footer(count, cx))
    }
    pub(crate) fn render_match_report_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(report) = self.match_report.as_ref() else {
            return div().into_any_element();
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if report.messages.is_empty() && report.failed == 0 {
            rows.push(
                div()
                    .w_full()
                    .py(px(10.))
                    .child(ui::empty_state(
                        "check",
                        "全部匹配成功",
                        "所选歌曲都已补全，不需要手动处理",
                    ))
                    .into_any_element(),
            );
        } else {
            for message in report.messages.iter().take(50) {
                rows.push(
                    div()
                        .w_full()
                        .px(px(14.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(ui::tokens::text_secondary())
                        .border_b_1()
                        .border_color(ui::tokens::border_soft())
                        .child(message.clone())
                        .into_any_element(),
                );
            }
        }
        ui::modal_scrim("match-report-dialog")
            .children(ui::layout_probe("match-report-dialog"))
            .child(ui::dialog_entrance(
                "match-report-entrance",
                ui::dialog_panel()
                    .children(ui::layout_probe("match-report-panel"))
                    .w_full()
                    .max_w(px(560.))
                    .max_h(px(480.))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.dismiss_top_layer(cx);
                    }))
                    .child(ui::dialog_header(
                        "匹配完成",
                        Some(format!(
                            "成功 {} 首 · 失败 {} 首 · 共 {} 首",
                            report.success, report.failed, report.total
                        )),
                        Some(
                            ui::icon_button("close-match-report", "x", "关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.match_report = None;
                                    this.close_overlay(crate::overlays::Overlay::MatchReport, cx);
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        div().flex_1().min_h_0().overflow_hidden().child(
                            div()
                                .id("match-report-scroll")
                                .size_full()
                                .py(px(8.))
                                .scrollable(ScrollbarAxis::Vertical)
                                .child(div().w_full().flex().flex_col().children(rows)),
                        ),
                    )
                    .child(ui::dialog_footer(
                        Some("失败项保持在曲库中，可稍后重试".into()),
                        vec![
                            ui::button("match-report-done", "知道了")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.match_report = None;
                                    this.close_overlay(crate::overlays::Overlay::MatchReport, cx);
                                }))
                                .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }
    pub(crate) fn render_library_folders_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        ui::modal_scrim("library-folders-dialog")
            .children(ui::layout_probe("library-folders-dialog"))
            .child(ui::dialog_entrance(
                "library-folders-entrance",
                ui::dialog_panel()
                    .children(ui::layout_probe("library-folders-panel"))
                    .w_full()
                    .max_w(px(640.))
                    .max_h(px(480.))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.dismiss_top_layer(cx);
                    }))
                    .child(ui::dialog_header(
                        "管理音乐文件夹",
                        Some("每个文件夹可单独设定扫描与新文件匹配策略".into()),
                        Some(
                            ui::icon_button("library-folders-close", "x", "关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_overlay(
                                        crate::overlays::Overlay::LibraryFolders,
                                        cx,
                                    );
                                }))
                                .into_any_element(),
                        ),
                    ))
                    .child(
                        // Scrollable requests full height, so the viewport is its parent.
                        div().flex_1().min_h_0().overflow_hidden().child(
                            div()
                                .id("library-folders-scroll")
                                .size_full()
                                .px(px(20.))
                                .py(px(16.))
                                .scrollable(ScrollbarAxis::Vertical)
                                .child(self.library_folder_preferences(cx)),
                        ),
                    )
                    .child(ui::dialog_footer(
                        Some(format!(
                            "{} 个音乐文件夹",
                            self.settings.library_folders.len()
                        )),
                        vec![
                            ui::button("library-folders-done", "完成")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_overlay(
                                        crate::overlays::Overlay::LibraryFolders,
                                        cx,
                                    );
                                }))
                                .into_any_element(),
                        ],
                    )),
            ))
            .into_any_element()
    }
    fn library_footer(&self, visible: usize, cx: &mut Context<Self>) -> Div {
        let count = self.selected_paths.len();
        let writable = count > 0
            && self
                .library_tracks
                .iter()
                .filter(|t| self.selected_paths.contains(&t.path))
                .all(|t| t.writable);
        let hint = if self.matching_busy {
            self.status.clone()
        } else if self.library_busy {
            "正在扫描音乐文件…".into()
        } else if count > 0 && !writable {
            "所选文件包含暂不支持标签写入的格式".into()
        } else if self.library_batch {
            "单击增减选择 · Shift 连选 · Ctrl+A 全选 · Esc 退出".into()
        } else if self.settings.library_double_click_matches {
            "双击匹配标签 · 右键查看更多".into()
        } else {
            "双击编辑标签 · 右键查看更多".into()
        };
        let summary = if count > 0 {
            format!("已选 {count} 首 · {hint}")
        } else {
            format!("{visible} 首歌曲 · {hint}")
        };
        let mut actions = Vec::new();
        if self.matching_busy {
            actions.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::loading_dots(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(ui::tokens::text_secondary())
                            .child(format!(
                                "匹配中 {}/{} · 成功 {}",
                                self.match_done, self.match_total, self.match_success
                            )),
                    )
                    .child(
                        ui::button("cancel-tag-matching", "停止").on_click(cx.listener(
                            |this, _, _, _| this.match_cancel.store(true, Ordering::Relaxed),
                        )),
                    )
                    .into_any_element(),
            );
        } else if writable {
            actions.push(
                ui::button("auto-match-selection", "自动匹配")
                    .child(ui::icon("scan-search", 14., muted()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let tracks = this
                            .library_tracks
                            .iter()
                            .filter(|t| this.selected_paths.contains(&t.path) && t.writable)
                            .cloned()
                            .collect();
                        this.run_auto_match(tracks, false, cx);
                    }))
                    .into_any_element(),
            );
        }
        ui::status_bar(summary, actions)
            .relative()
            .children(ui::layout_probe("library-footer"))
    }
}
#[cfg(test)]
mod tests {
    use super::{
        LIBRARY_GROUP_ROW_HEIGHT, LibraryDisplayRow, grid_geometry, sticky_library_folder,
    };
    use std::path::PathBuf;
    #[test]
    fn grid_fits_all_supported_widths() {
        for width in [460., 500., 580., 820., 940., 1600., 3000.] {
            let (n, w) = grid_geometry(width, 512.);
            assert!(w >= 180.);
            assert!(w + 100. <= 314.);
            assert!(n as f32 * w + (n - 1) as f32 * 16. <= width - 48.);
        }
    }

    #[test]
    fn sticky_folder_tracks_the_top_visible_group() {
        let rows = vec![
            LibraryDisplayRow::Folder(PathBuf::from("album-a"), 2),
            LibraryDisplayRow::Tracks(vec![0]),
            LibraryDisplayRow::Tracks(vec![1]),
            LibraryDisplayRow::Folder(PathBuf::from("album-b"), 1),
            LibraryDisplayRow::Tracks(vec![2]),
        ];

        assert_eq!(
            sticky_library_folder(&rows, 0.),
            Some(super::StickyLibraryFolder {
                path: PathBuf::from("album-a"),
                count: 2,
                offset_y: 0.,
            })
        );
        assert_eq!(
            sticky_library_folder(&rows, LIBRARY_GROUP_ROW_HEIGHT),
            Some(super::StickyLibraryFolder {
                path: PathBuf::from("album-a"),
                count: 2,
                offset_y: 0.,
            })
        );
        let pushed = sticky_library_folder(&rows, LIBRARY_GROUP_ROW_HEIGHT * 2.5).unwrap();
        assert_eq!(pushed.path, PathBuf::from("album-a"));
        assert_eq!(pushed.offset_y, -40.);
        assert_eq!(
            sticky_library_folder(&rows, LIBRARY_GROUP_ROW_HEIGHT * 3.),
            Some(super::StickyLibraryFolder {
                path: PathBuf::from("album-b"),
                count: 1,
                offset_y: 0.,
            })
        );
        assert_eq!(
            sticky_library_folder(&rows, LIBRARY_GROUP_ROW_HEIGHT * 4.),
            Some(super::StickyLibraryFolder {
                path: PathBuf::from("album-b"),
                count: 1,
                offset_y: 0.,
            })
        );
    }
}
