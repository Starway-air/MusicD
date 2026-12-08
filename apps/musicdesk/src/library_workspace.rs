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

const LIBRARY_CACHE_LIMIT: usize = 600;
/// Paths loaded per background page request. A page is deliberately larger than
/// a screen so normal scrolling does not keep showing placeholders.
pub(crate) const LIBRARY_PAGE_SIZE: usize = 200;

/// What the visible path list was computed from. When any of these changes the
/// list is rebuilt (SQL when the index is available, in-memory otherwise).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LibraryViewSignature {
    query: String,
    sort: settings::LibrarySort,
    descending: bool,
    grouped: bool,
    health: crate::library_health::HealthFilter,
}

pub(crate) fn load_library_summary(
    index: Option<index::SharedIndex>,
    path: PathBuf,
) -> library::LibraryTrack {
    let (modified_time, created_time) = library::file_times(&path);
    if let Some(track) = index::cached_track_for(index.as_ref(), &path, modified_time, created_time)
    {
        return track;
    }
    library::read_track_summary(&path).unwrap_or_else(|_| library::LibraryTrack {
        path: path.clone(),
        metadata: Default::default(),
        duration_seconds: 0,
        writable: false,
        modified_time,
        created_time,
    })
}

/// Evicts the oldest cached rows down to `limit`, never dropping `keep`.
pub(crate) fn trim_library_cache_map(
    cache: &mut std::collections::HashMap<PathBuf, library::LibraryTrack>,
    order: &mut std::collections::VecDeque<PathBuf>,
    keep: Option<&std::path::Path>,
    limit: usize,
) {
    if cache.len() <= limit {
        return;
    }
    let excess = cache.len() - limit;
    let mut removed = 0;
    let mut retained = std::collections::VecDeque::with_capacity(order.len());
    while let Some(path) = order.pop_front() {
        if removed < excess && Some(path.as_path()) != keep {
            cache.remove(&path);
            removed += 1;
        } else {
            retained.push_back(path);
        }
    }
    *order = retained;
}
impl MusicDesk {
    /// Resolves one list row, either from the loaded page window or from the
    /// index-unavailable fallback.
    pub(crate) fn library_track(&self, path: &std::path::Path) -> Option<&library::LibraryTrack> {
        self.library_cache.get(path).or_else(|| {
            self.library_fallback
                .iter()
                .find(|track| track.path == path)
        })
    }

    #[cfg(debug_assertions)]
    pub(crate) fn library_track_mut(
        &mut self,
        path: &std::path::Path,
    ) -> Option<&mut library::LibraryTrack> {
        if self.library_cache.contains_key(path) {
            return self.library_cache.get_mut(path);
        }
        self.library_fallback
            .iter_mut()
            .find(|track| track.path == path)
    }

    /// Replaces the whole in-memory library. Used by the debug fixtures and by
    /// scans when the SQLite index is unavailable; fills the path list, the
    /// page cache and the fallback summaries.
    pub(crate) fn set_library_tracks(&mut self, tracks: Vec<library::LibraryTrack>, cx: &App) {
        self.library_fallback = tracks;
        self.library_cache.clear();
        self.library_cache_order.clear();
        self.library_loading.clear();
        let seeded: Vec<_> = self
            .library_fallback
            .iter()
            .take(LIBRARY_CACHE_LIMIT)
            .cloned()
            .collect();
        for track in seeded {
            self.insert_library_cache(track);
        }
        self.rebuild_fallback_view(cx);
        self.library_view_signature = Some(self.current_library_view_signature(cx));
    }

    pub(crate) fn current_library_view_signature(&self, cx: &App) -> LibraryViewSignature {
        LibraryViewSignature {
            query: self.library_filter.read(cx).value().trim().to_lowercase(),
            sort: self.settings.library_sort,
            descending: self.settings.library_sort_descending,
            grouped: self.settings.library_group_by_folder,
            health: self.library_health_filter,
        }
    }

    /// Drops the cached signature so the next render rebuilds the list.
    pub(crate) fn invalidate_library_view(&mut self) {
        self.library_view_signature = None;
    }

    /// Puts one loaded summary in the bounded cache (most recent 600 rows).
    pub(crate) fn insert_library_cache(&mut self, track: library::LibraryTrack) {
        let path = track.path.clone();
        if !self.library_cache.contains_key(&path) {
            self.library_cache_order.push_back(path.clone());
        }
        self.library_cache.insert(path, track);
        self.trim_library_cache();
    }

    fn trim_library_cache(&mut self) {
        trim_library_cache_map(
            &mut self.library_cache,
            &mut self.library_cache_order,
            self.selected_library_path.as_deref(),
            LIBRARY_CACHE_LIMIT,
        );
    }

    fn rebuild_fallback_view(&mut self, cx: &App) {
        let query = self.library_filter.read(cx).value().to_lowercase();
        let health = self.library_health_filter;
        let all_refs: Vec<&library::LibraryTrack> = self.library_fallback.iter().collect();
        let (dup_groups, dup_set) = if health == crate::library_health::HealthFilter::Duplicates {
            let groups = crate::library_health::find_duplicate_groups(&all_refs);
            let set = crate::library_health::duplicate_path_set(&groups);
            (groups, set)
        } else {
            (Vec::new(), std::collections::HashSet::new())
        };
        let mut indices: Vec<usize> = self
            .library_fallback
            .iter()
            .enumerate()
            .filter(|(_, track)| {
                let text_ok = query.is_empty()
                    || format!(
                        "{} {} {} {}",
                        track.metadata.title,
                        track.metadata.artist,
                        track.metadata.album,
                        track.path.display()
                    )
                    .to_lowercase()
                    .contains(&query);
                text_ok && crate::library_health::matches_health_filter(track, health, &dup_set)
            })
            .map(|(index, _)| index)
            .collect();
        self.library_duplicate_groups = dup_groups;
        self.library_duplicate_paths = dup_set;
        library::sort_indices(
            &self.library_fallback,
            &mut indices,
            self.settings.library_sort,
            self.settings.library_sort_descending,
        );
        if self.settings.library_group_by_folder {
            indices.sort_by(|left, right| {
                self.library_fallback[*left]
                    .path
                    .parent()
                    .cmp(&self.library_fallback[*right].path.parent())
            });
        }
        self.library_paths = indices
            .into_iter()
            .map(|index| self.library_fallback[index].path.clone())
            .collect();
    }

    /// Syncs the visible path list with the filter/sort/group controls.
    ///
    /// With a usable index the ordering and filtering happen in SQLite on a
    /// blocking worker; the UI thread only receives the path list. Without an
    /// index the (much smaller) fallback summaries are filtered in memory.
    pub(crate) fn ensure_library_view(&mut self, cx: &mut Context<Self>) {
        let signature = self.current_library_view_signature(cx);
        if self.library_view_signature.as_ref() == Some(&signature) {
            return;
        }
        self.library_view_signature = Some(signature);
        self.refresh_library_view(cx);
    }

    pub(crate) fn refresh_library_view(&mut self, cx: &mut Context<Self>) {
        let signature = self.current_library_view_signature(cx);
        self.library_view_signature = Some(signature.clone());
        self.library_view_generation = self.library_view_generation.wrapping_add(1);
        let generation = self.library_view_generation;
        if !self.library_fallback.is_empty() || self.library_index.is_none() {
            self.rebuild_fallback_view(cx);
            let paths = self
                .library_paths
                .iter()
                .take(LIBRARY_PAGE_SIZE)
                .cloned()
                .collect();
            self.request_library_page_paths(paths, cx);
            cx.notify();
            return;
        }
        let Some(index) = self.library_index.clone() else {
            return;
        };
        let filter = (!signature.query.is_empty()).then(|| signature.query.clone());
        let sort = signature.sort;
        let descending = signature.descending;
        let grouped = signature.grouped;
        let health = signature.health;
        let task = self.runtime.spawn_blocking(move || {
            let paths = {
                let index = index.lock().ok()?;
                index
                    .query_path_list(filter.as_deref(), sort, descending, grouped, 1_000_000)
                    .ok()?
            };
            if health == crate::library_health::HealthFilter::All {
                return Some((paths, Vec::new(), std::collections::HashSet::new()));
            }
            let loaded: Vec<library::LibraryTrack> = paths
                .into_iter()
                .map(|path| load_library_summary(Some(index.clone()), path))
                .collect();
            let refs: Vec<&library::LibraryTrack> = loaded.iter().collect();
            let (groups, dup_set) = if health == crate::library_health::HealthFilter::Duplicates {
                let g = crate::library_health::find_duplicate_groups(&refs);
                let s = crate::library_health::duplicate_path_set(&g);
                (g, s)
            } else {
                (Vec::new(), std::collections::HashSet::new())
            };
            let filtered = loaded
                .into_iter()
                .filter(|track| {
                    crate::library_health::matches_health_filter(track, health, &dup_set)
                })
                .map(|track| track.path)
                .collect();
            Some((filtered, groups, dup_set))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some((paths, groups, dup_set))) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.library_view_generation != generation {
                    return;
                }
                this.library_paths = paths;
                this.library_duplicate_groups = groups;
                this.library_duplicate_paths = dup_set;
                let paths = this
                    .library_paths
                    .iter()
                    .take(LIBRARY_PAGE_SIZE)
                    .cloned()
                    .collect();
                this.request_library_page_paths(paths, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn request_library_page(&mut self, start: usize, end: usize, cx: &mut Context<Self>) {
        let end = end.min(self.library_paths.len());
        if start >= end {
            return;
        }
        let paths = self.library_paths[start..end].to_vec();
        self.request_library_page_paths(paths, cx);
    }

    pub(crate) fn request_library_page_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let mut missing = Vec::new();
        for path in paths {
            if self.library_track(&path).is_some() {
                continue;
            }
            if self.library_loading.insert(path.clone()) {
                missing.push(path);
            }
        }
        if missing.is_empty() {
            return;
        }
        let index = self.library_index.clone();
        let generation = self.library_view_generation;
        let task = self.runtime.spawn_blocking(move || {
            missing
                .into_iter()
                .map(|path| load_library_summary(index.clone(), path))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let Ok(tracks) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for track in tracks {
                    let path = track.path.clone();
                    this.library_loading.remove(&path);
                    if this.library_view_generation == generation
                        || this.selected_library_path.as_ref() == Some(&path)
                        || this.selected_paths.contains(&path)
                        || this.library_fallback.iter().any(|row| row.path == path)
                    {
                        this.insert_library_cache(track);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn select_all_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable;
        if self.overlays.top().is_some() {
            cx.propagate();
            return;
        }
        if self.page == Page::Settings {
            if !self.select_all_sources_for_page(self.settings_page, window, cx) {
                cx.propagate();
            }
            return;
        }
        if self.page == Page::Workbench {
            if self.workbench_page != crate::workbench::home::WorkbenchPage::Home
                || self.workbench_chat_open
                || self.workbench_ui.action_picker.is_some()
                || self.workbench_ui.action_group_modal.is_some()
                || self.workbench_run_dialog.is_some()
                || self.workbench_pending_action_import.is_some()
                || self.workbench_pending_flow_import.is_some()
                || self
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
                || self
                    .workbench_ui
                    .action_source_input
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            {
                cx.propagate();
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
            cx.propagate();
            return;
        }
        self.ensure_library_view(cx);
        self.selected_paths = self.library_paths.iter().cloned().collect();
        cx.notify();
    }
    pub(crate) fn library_command(
        &mut self,
        action: &LibraryCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_library_view(cx);
        if action.command == 7 {
            self.audition_local_track(action.path.clone(), cx);
            return;
        }
        if action.command >= 5 {
            let path = action.path.clone();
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
        let Some(track) = self.library_track(&action.path).cloned() else {
            // The row was evicted or loaded after the click; fetch it and let
            // the user retry instead of blocking the UI thread on a tag read.
            self.request_library_page_paths(vec![action.path.clone()], cx);
            return;
        };
        if self.matching_busy || !track.writable {
            return;
        }
        if action.command == 4 {
            if !self.selected_paths.contains(&track.path) {
                self.selected_paths.clear();
                self.selected_paths.insert(track.path.clone());
            }
            let paths: Vec<_> = self.selected_paths.iter().cloned().collect();
            self.run_auto_match_paths(paths, false, cx);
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
        card_width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = self.library_paths[index].clone();
        let Some(track) = self.library_track(&path).cloned() else {
            return self.library_placeholder(index, card_width);
        };
        let selected = self.selected_paths.contains(&track.path);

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
        let play_path_card = path.clone();
        let play_path_row = path.clone();
        let audition_key = format!("local:{}", path.display());
        let playing_this = self.is_auditioning_key(&audition_key);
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
                .child(ui::overflow_text(
                    ("lib-card-title", index),
                    title,
                    13.,
                    FontWeight::MEDIUM,
                    ui::tokens::text(),
                    None,
                    false,
                ))
                .child(ui::overflow_text(
                    ("lib-card-artist", index),
                    artist,
                    12.,
                    FontWeight::NORMAL,
                    muted(),
                    None,
                    false,
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(ui::overflow_text(
                            ("lib-card-album", index),
                            album,
                            12.,
                            FontWeight::NORMAL,
                            muted(),
                            None,
                            false,
                        )))
                        .child(label(format).flex_none())
                        .child(
                            div()
                                .id(("library-card-audition", index))
                                .size(px(24.))
                                .flex_none()
                                .rounded(px(6.))
                                .bg(if playing_this {
                                    ui::tokens::accent_soft()
                                } else {
                                    ui::tokens::subtle()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(ui::tokens::accent_soft()))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.audition_local_track(play_path_card.clone(), cx);
                                }))
                                .child(ui::icon(
                                    if playing_this { "pause" } else { "play" },
                                    13.,
                                    if playing_this {
                                        ui::tokens::accent()
                                    } else {
                                        ui::tokens::text_secondary()
                                    },
                                )),
                        ),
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
                .child(
                    div()
                        .id(("library-row-audition", index))
                        .size(px(28.))
                        .flex_none()
                        .rounded(px(ui::metrics::RADIUS_CONTROL))
                        .bg(if playing_this {
                            ui::tokens::accent_soft()
                        } else {
                            ui::tokens::subtle()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::tokens::accent_soft()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.audition_local_track(play_path_row.clone(), cx);
                        }))
                        .child(ui::icon(
                            if playing_this { "pause" } else { "play" },
                            14.,
                            if playing_this {
                                ui::tokens::accent()
                            } else {
                                ui::tokens::text_secondary()
                            },
                        )),
                )
                .child(cover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(ui::overflow_text(
                            ("lib-row-title", index),
                            title,
                            13.,
                            FontWeight::MEDIUM,
                            ui::tokens::text(),
                            None,
                            false,
                        ))
                        .child(ui::overflow_text(
                            ("lib-row-sub", index),
                            if album.trim().is_empty() {
                                artist
                            } else {
                                format!("{artist} · {album}")
                            },
                            12.,
                            FontWeight::NORMAL,
                            muted(),
                            None,
                            false,
                        )),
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
            MouseButton::Left,
            cx.listener({
                let drag_item = path.clone();
                move |this, event: &MouseDownEvent, _, _| {
                    let drag_paths = if this.selected_paths.contains(&drag_item)
                        && !this.selected_paths.is_empty()
                    {
                        let mut ordered: Vec<PathBuf> = this
                            .library_paths
                            .iter()
                            .filter(|p| this.selected_paths.contains(*p))
                            .cloned()
                            .collect();
                        if ordered.is_empty() {
                            ordered.push(drag_item.clone());
                        }
                        ordered
                    } else {
                        vec![drag_item.clone()]
                    };
                    this.library_drag_origin = Some((event.position, drag_paths));
                    this.library_drag_active = false;
                }
            }),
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
            if this.library_drag_active {
                this.library_drag_active = false;
                return;
            }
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
                    &this.library_paths,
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

    /// Fixed-size stand-in shown until the background page load fills the row.
    fn library_placeholder(&self, index: usize, card_width: Option<f32>) -> AnyElement {
        let loading = label("加载中…").text_color(muted());
        let mut item = div()
            .id(("library-placeholder", index))
            .relative()
            .min_w_0()
            .overflow_hidden()
            .border_1()
            .border_color(line())
            .bg(theme_color(0xffffff, 0x222326))
            .rounded(px(if card_width.is_some() { 14. } else { 9. }));
        if let Some(width) = card_width {
            item = item
                .w(px(width))
                .h(px(width + 100.))
                .p(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .child(loading);
        } else {
            item = item
                .h(px(64.))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .child(loading);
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
        .into_any_element()
    }
    fn library_menu_items(&self) -> Vec<(usize, &'static str, &'static str)> {
        let Some(menu) = &self.library_menu else {
            return Vec::new();
        };
        let writable = self
            .library_track(&menu.path)
            .is_some_and(|track| track.writable)
            && !self.matching_busy;
        let mut items = Vec::new();
        if self.selected_paths.len() <= 1 {
            items.push((7, "play", "试听歌曲"));
        }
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
                    .snap_to_window_with_margin(px(8.))
                    .child(ui::fade_panel(
                        "library-ctx-menu-anim",
                        self.anim.popover_seq,
                        menu,
                    )),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
    pub(crate) fn render_library(&mut self, cx: &mut Context<Self>, _: Rgba, _: Rgba) -> Div {
        if self.lyric_editor_open {
            return div().size_full().min_h_0().flex_1().child(ui::fade_panel(
                "lyric-editor-transition",
                self.anim.editor_seq,
                self.render_lyric_editor(cx),
            ));
        }
        if self.editor_open {
            return div().size_full().min_h_0().flex_1().child(ui::fade_panel(
                "tag-editor-transition",
                self.anim.editor_seq,
                self.render_tag_workspace(cx),
            ));
        }
        self.ensure_library_view(cx);
        let indices: Vec<usize> = (0..self.library_paths.len()).collect();
        let count = indices.len();
        let grouped = self.settings.library_group_by_folder;
        let grid = self.settings.library_grid && !grouped;
        let (columns, card_width) = if grid {
            grid_geometry(self.workspace_width, self.workspace_height)
        } else {
            (1, 0.)
        };
        let row_height = if grouped {
            LIBRARY_GROUP_ROW_HEIGHT
        } else if grid {
            card_width + 116.
        } else {
            68.
        };
        let display_rows = if grouped {
            let mut groups = std::collections::BTreeMap::<PathBuf, Vec<usize>>::new();
            for index in &indices {
                let folder = self.library_paths[*index]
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
        // Load a page around the visible window instead of the whole library.
        let first_visible = (scroll_y.max(0.) / row_height).floor() as usize;
        let visible_rows = (self.workspace_height.max(100.) / row_height).ceil() as usize + 2;
        if grouped {
            let pad = LIBRARY_PAGE_SIZE / 4;
            let row_start = first_visible.saturating_sub(pad);
            let row_end = (first_visible + visible_rows + pad).min(display_rows.len());
            let mut visible_paths = Vec::new();
            for row in &display_rows[row_start..row_end] {
                if let LibraryDisplayRow::Tracks(row_tracks) = row {
                    for &idx in row_tracks {
                        if let Some(path) = self.library_paths.get(idx) {
                            visible_paths.push(path.clone());
                        }
                    }
                }
            }
            self.request_library_page_paths(visible_paths, cx);
        } else {
            let mut first_path = None;
            let mut last_path = 0;
            for row in display_rows
                .iter()
                .skip(first_visible)
                .take(visible_rows.max(1))
            {
                if let LibraryDisplayRow::Tracks(row_tracks) = row {
                    first_path.get_or_insert(row_tracks[0]);
                    last_path = *row_tracks.last().unwrap();
                }
            }
            if let Some(first) = first_path {
                let start = first.saturating_sub(LIBRARY_PAGE_SIZE / 4);
                let end = (start + LIBRARY_PAGE_SIZE)
                    .min(self.library_paths.len())
                    .max(last_path + 1);
                self.request_library_page(start, end, cx);
            }
        }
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
        div().size_full().min_h_0().flex().flex_col().child(
            div()
                .id("library-dnd-surface")
                .size_full()
                .relative()
                .min_h_0()
                .flex()
                .flex_col()
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    if this.library_drag_active {
                        this.library_drag_active = false;
                        this.library_drag_origin = None;
                        return;
                    }
                    this.library_import_external(paths.paths().to_vec(), cx);
                }))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        this.library_drag_active = false;
                        this.library_drag_origin = None;
                        return;
                    }
                    if !this.library_drag_active
                        && let Some((origin, paths)) = this.library_drag_origin.as_ref()
                    {
                        let dx = f32::from(event.position.x - origin.x);
                        let dy = f32::from(event.position.y - origin.y);
                        if dx * dx + dy * dy >= 49.0 {
                            let paths = paths.clone();
                            this.library_drag_origin = None;
                            this.library_drag_active = true;
                            let _ = crate::file_actions::start_external_drag(window, &paths);
                        }
                    }
                }))
                .child(ui::page_header(
                    "本地曲库",
                    Some(if self.settings.library_folders.len() == 1 {
                        self.settings.library_folders[0].path.display().to_string()
                    } else if self.settings.library_folders.is_empty() {
                        "添加文件夹开始管理音乐".into()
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
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(4.))
                                        .children(
                                            [
                                                crate::library_health::HealthFilter::All,
                                                crate::library_health::HealthFilter::MissingCover,
                                                crate::library_health::HealthFilter::MissingLyrics,
                                                crate::library_health::HealthFilter::MissingArtistOrAlbum,
                                                crate::library_health::HealthFilter::Duplicates,
                                            ]
                                            .into_iter()
                                            .enumerate()
                                            .map(|(idx, filter)| {
                                                ui::filter_chip(
                                                    ("lib-health-filter", idx),
                                                    filter.label(),
                                                    self.library_health_filter == filter,
                                                )
                                                .on_click(
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.library_health_filter = filter;
                                                        this.refresh_library_view(cx);
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                        )
                                        .when(
                                            self.library_health_filter
                                                == crate::library_health::HealthFilter::Duplicates
                                                && !self.library_duplicate_groups.is_empty(),
                                            |row| {
                                                let redundant_count: usize = self
                                                    .library_duplicate_groups
                                                    .iter()
                                                    .map(|g| g.redundant.len())
                                                    .sum();
                                                row.child(
                                                    ui::icon_button(
                                                        "lib-select-redundant",
                                                        "trash-2",
                                                        format!(
                                                            "一键选中 {redundant_count} 首低质重复曲目"
                                                        ),
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.selected_paths = this
                                                            .library_duplicate_groups
                                                            .iter()
                                                            .flat_map(|g| g.redundant.iter().cloned())
                                                            .collect();
                                                        this.library_batch = true;
                                                        let count = this.selected_paths.len();
                                                        this.show_toast(
                                                            &format!(
                                                                "已选中 {count} 首建议清理的重复曲目（已保留无损/高码率版本）"
                                                            ),
                                                            false,
                                                            cx,
                                                        );
                                                        cx.notify();
                                                    })),
                                                )
                                            },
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
                                                    this.scrollers
                                                        .library
                                                        .scroll_to_item(0, ScrollStrategy::Top);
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
                                        .map(
                                            |(on, glyph, tip)| {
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
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.settings.library_grid = on;
                                                    if on {
                                                        this.settings.library_group_by_folder =
                                                            false;
                                                    }
                                                    this.scrollers
                                                        .library
                                                        .scroll_to_item(0, ScrollStrategy::Top);
                                                    this.persist_preferences(cx);
                                                }))
                                            },
                                        ),
                                    ),
                                ),
                        )
                        .when(!self.watch_report.is_empty() && !self.matching_busy, |d| {
                            d.child(
                                div().h(px(44.)).flex_none().overflow_hidden().child(
                                    div()
                                        .id("library-match-report")
                                        .pr(px(ui::metrics::SCROLLBAR_GUTTER))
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
                        .when(count > 0, |d| {
                            d.child(ui::fade_panel(
                                "library-list-view-transition",
                                self.anim.lib_view_seq,
                                div().size_full().child(list),
                            ))
                        })
                        .when(count == 0, |d| {
                            d.child(workspace::empty(
                                "library",
                                "暂无歌曲",
                                "添加音乐文件夹或调整筛选条件",
                            ))
                        }),
                )
                .child(self.library_footer(count, cx)),
        )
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
                        "全部匹配完成",
                        "所选歌曲已全部写入",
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
                                .min_w_0()
                                .pl(px(16.))
                                .pr(px(22.))
                                .py(px(8.))
                                .scrollable(ScrollbarAxis::Vertical)
                                .child(div().w_full().min_w_0().flex().flex_col().children(rows)),
                        ),
                    )
                    .child(ui::dialog_footer(
                        Some("失败项保留原状，可稍后重试".into()),
                        vec![
                            ui::icon_button_primary("match-report-done", "check", "知道了", true)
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
                        "音乐文件夹",
                        Some("独立配置各目录的扫描与自动匹配".into()),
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
                                .pl(px(20.))
                                .pr(px(26.))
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
                            ui::icon_button_primary("library-folders-done", "check", "完成", true)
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
        // Unknown (not yet loaded) rows are optimistically treated as writable;
        // the batch loader re-checks each file before matching.
        let writable = count > 0
            && self
                .selected_paths
                .iter()
                .filter_map(|path| self.library_track(path))
                .all(|track| track.writable);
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
                        ui::icon_button_danger("cancel-tag-matching", "square", "停止批量自动匹配")
                            .on_click(cx.listener(|this, _, _, _| {
                                this.match_cancel.store(true, Ordering::Relaxed)
                            })),
                    )
                    .into_any_element(),
            );
        } else if writable {
            actions.push(
                ui::primary_button("auto-match-selection", "scan-search", "自动匹配")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let paths = this.selected_paths.iter().cloned().collect();
                        this.run_auto_match_paths(paths, false, cx);
                    }))
                    .into_any_element(),
            );
        }
        ui::status_bar(summary, actions)
            .relative()
            .children(ui::layout_probe("library-footer"))
    }

    pub(crate) fn library_import_external(
        &mut self,
        dropped: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for path in dropped {
            if path.is_dir() {
                if !self
                    .settings
                    .library_folders
                    .iter()
                    .any(|f| f.path == path || path.starts_with(&f.path))
                {
                    folders.push(path);
                }
            } else if crate::domain::supported_audio_path(&path) {
                files.push(path);
            }
        }
        if !folders.is_empty() {
            let added = folders.len();
            for folder in folders {
                self.settings
                    .library_folders
                    .push(crate::settings::LibraryFolder {
                        path: folder,
                        auto_scan: true,
                        auto_match: false,
                    });
            }
            if let Err(error) = crate::settings::save_settings(&self.settings) {
                self.show_toast(&format!("保存曲库文件夹失败：{error}"), true, cx);
                return;
            }
            self.scan_library(cx);
            self.show_toast(&format!("已添加 {added} 个曲库文件夹并开始扫描"), false, cx);
        }
        if files.is_empty() {
            if self.settings.library_folders.is_empty() {
                self.show_toast("未检测到支持的音频文件或文件夹", false, cx);
            }
            return;
        }
        let index = self.library_index.clone();
        let task = self.runtime.spawn_blocking(move || {
            let mut imported = Vec::new();
            for path in files {
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                if let Ok(track) = crate::library::read_track_summary(&path) {
                    crate::index::store_track(index.as_ref(), &path, meta.len(), modified, &track);
                    imported.push(track);
                }
            }
            imported
        });
        cx.spawn(async move |this, cx| {
            let imported = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if imported.is_empty() {
                    this.show_toast("未能读取拖入的音频文件", true, cx);
                    return;
                }
                let count = imported.len();
                let use_fallback =
                    this.library_index.is_none() || !this.library_fallback.is_empty();
                for track in imported {
                    if use_fallback {
                        let path = track.path.clone();
                        if let Some(pos) = this
                            .library_fallback
                            .iter()
                            .position(|existing| existing.path == path)
                        {
                            this.library_fallback[pos] = track.clone();
                        } else {
                            this.library_fallback.push(track.clone());
                        }
                    }
                    this.insert_library_cache(track);
                }
                this.library_view_signature = None;
                this.refresh_library_view(cx);
                this.show_toast(&format!("已导入 {count} 首音频到曲库"), false, cx);
            });
        })
        .detach();
    }
}
#[cfg(test)]
mod tests {
    use super::{
        LIBRARY_GROUP_ROW_HEIGHT, LibraryDisplayRow, grid_geometry, sticky_library_folder,
        trim_library_cache_map,
    };
    use std::path::PathBuf;
    #[test]
    fn the_page_cache_stays_bounded_and_keeps_the_selected_row() {
        use std::collections::{HashMap, VecDeque};
        let mut cache = HashMap::new();
        let mut order = VecDeque::new();
        for index in 0..700 {
            let path = PathBuf::from(format!("track-{index}.mp3"));
            cache.insert(
                path.clone(),
                crate::library::LibraryTrack {
                    path: path.clone(),
                    metadata: Default::default(),
                    duration_seconds: 0,
                    writable: false,
                    modified_time: 0,
                    created_time: 0,
                },
            );
            order.push_back(path);
        }
        let selected = PathBuf::from("track-0.mp3");
        trim_library_cache_map(&mut cache, &mut order, Some(selected.as_path()), 600);
        assert_eq!(cache.len(), 600, "eviction must honour the cache limit");
        assert!(
            cache.contains_key(&selected),
            "the currently selected row must never be evicted"
        );
        assert_eq!(order.len(), 600);
    }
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
