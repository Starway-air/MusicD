//! Library views share selection, commands and virtualized cover loading.
use crate::workspace::{LIBRARY_TOOL_SIZE, MatchScope, label, line, muted};
use crate::*;
use gpui::{prelude::*, *};
use gpui_component::scroll::{ScrollHandleOffsetable, ScrollableElement};
use std::path::PathBuf;

const LIBRARY_GROUP_ROW_HEIGHT: f32 = 80.;
const LIBRARY_ROW_PAD: f32 = 12.;
const LIBRARY_ROW_GAP: f32 = 12.;
const LIBRARY_ROW_COVER: f32 = 42.;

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

enum LibraryDisplayRow<'a> {
    Folder(&'a PathBuf, usize),
    Tracks(std::ops::Range<usize>),
}

struct FolderRows {
    start: usize,
    path: PathBuf,
    tracks: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct LibraryGroups {
    folders: Vec<FolderRows>,
    len: usize,
}

impl LibraryGroups {
    fn build(paths: &[PathBuf], collapsed: &std::collections::HashSet<PathBuf>) -> Self {
        // A grouping toggle can be rendered before the sorted SQL results arrive.
        // Preserve the current order within each folder even for interleaved input.
        let mut by_folder = std::collections::BTreeMap::<_, Vec<usize>>::new();
        for (index, path) in paths.iter().enumerate() {
            by_folder
                .entry(path.parent().unwrap_or_else(|| std::path::Path::new("")))
                .or_default()
                .push(index);
        }
        let mut rows = Self::default();
        for (path, tracks) in by_folder {
            let start = rows.len;
            rows.len += 1;
            if !collapsed.contains(path) {
                rows.len += tracks.len();
            }
            rows.folders.push(FolderRows {
                start,
                path: path.to_owned(),
                tracks,
            });
        }
        rows
    }

    fn folder_at(&self, row: usize) -> Option<usize> {
        self.folders
            .partition_point(|folder| folder.start <= row)
            .checked_sub(1)
    }

    fn group_range(&self, row: usize) -> Option<std::ops::Range<usize>> {
        if row >= self.len {
            return None;
        }
        let index = self.folder_at(row)?;
        let start = self.folders[index].start;
        let end = self
            .folders
            .get(index + 1)
            .map_or(self.len, |next| next.start);
        Some(start..end)
    }

    fn row(&self, row: usize) -> Option<LibraryDisplayRow<'_>> {
        if row >= self.len {
            return None;
        }
        let folder = &self.folders[self.folder_at(row)?];
        if row == folder.start {
            return Some(LibraryDisplayRow::Folder(&folder.path, folder.tracks.len()));
        }
        let index = folder.tracks[row - folder.start - 1];
        Some(LibraryDisplayRow::Tracks(index..index + 1))
    }
}

fn track_range(row: usize, columns: usize, count: usize) -> std::ops::Range<usize> {
    let start = row.saturating_mul(columns).min(count);
    start..start.saturating_add(columns).min(count)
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

/// Treat Ctrl+A during an asynchronous filter as a request for the incoming
/// rows. It must never select the previous, potentially unfiltered, library.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ViewFetch {
    #[default]
    Idle,
    Loading,
    SelectAll,
}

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
    let mut protected = None;
    while cache.len() > limit {
        let Some(path) = order.pop_front() else { break };
        if Some(path.as_path()) == keep {
            protected = Some(path);
        } else {
            cache.remove(&path);
        }
    }
    if let Some(path) = protected {
        order.push_front(path);
    }
}
impl MusicDesk {
    pub(crate) fn set_library_paths(&mut self, paths: Vec<PathBuf>) {
        self.library_paths = paths;
        self.library_groups = None;
    }

    fn toggle_library_folder(&mut self, path: &PathBuf, row: usize) {
        self.scrollers.library_motion.hold_group(
            &self.scrollers.library,
            row,
            LIBRARY_GROUP_ROW_HEIGHT,
        );
        if !self.library_collapsed_folders.remove(path) {
            self.library_collapsed_folders.insert(path.clone());
        }
        self.library_groups = None;
    }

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
    pub(crate) fn set_library_tracks(&mut self, tracks: Vec<library::LibraryTrack>) {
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
        self.rebuild_fallback_view();
        self.library_view_signature = Some(self.current_library_view_signature());
    }

    pub(crate) fn commit_library_filter(&mut self, cx: &mut Context<Self>) {
        let query = self.library_filter.read(cx).value().trim().to_lowercase();
        // A pending timer may have cancelled an in-flight query even when
        // typing and erasing restored the original text.
        if self.library_filter_timer.take().is_some() || query != self.library_query {
            self.library_query = query;
            self.refresh_library_view(cx);
        }
    }

    pub(crate) fn current_library_view_signature(&self) -> LibraryViewSignature {
        LibraryViewSignature {
            query: self.library_query.clone(),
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

    fn rebuild_fallback_view(&mut self) {
        let query = self.library_query.as_str();
        let health = self.library_health_filter;
        let (dup_groups, dup_set) = if health == crate::library_health::HealthFilter::Duplicates {
            let all_refs: Vec<&library::LibraryTrack> = self.library_fallback.iter().collect();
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
                    .contains(query);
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
        let paths = indices
            .into_iter()
            .map(|index| self.library_fallback[index].path.clone())
            .collect();
        self.set_library_paths(paths);
    }

    /// Syncs the visible path list with the filter/sort/group controls.
    ///
    /// With a usable index the ordering and filtering happen in SQLite on a
    /// blocking worker; the UI thread only receives the path list. Without an
    /// index the (much smaller) fallback summaries are filtered in memory.
    pub(crate) fn ensure_library_view(&mut self, cx: &mut Context<Self>) {
        let signature = self.current_library_view_signature();
        if self.library_view_signature.as_ref() == Some(&signature) {
            return;
        }
        self.refresh_library_view(cx);
    }

    pub(crate) fn refresh_library_view(&mut self, cx: &mut Context<Self>) {
        if self.library_filter_timer.is_some() {
            return;
        }
        let signature = self.current_library_view_signature();
        self.library_view_signature = Some(signature.clone());
        let (view_ticket, view_cancel) = self.library_view_scope.begin();
        self.library_view_generation = self.library_view_generation.wrapping_add(1);
        let generation = self.library_view_generation;
        if !self.library_fallback.is_empty() || self.library_index.is_none() {
            self.library_view_fetch = ViewFetch::Idle;
            self.rebuild_fallback_view();
            cx.notify();
            return;
        }
        let Some(index) = self.library_index.clone() else {
            return;
        };
        self.library_view_fetch = ViewFetch::Loading;
        let filter = (!signature.query.is_empty()).then_some(signature.query);
        let sort = signature.sort;
        let descending = signature.descending;
        let grouped = signature.grouped;
        let health = signature.health;
        let task = self.runtime.spawn_blocking(move || {
            if view_cancel.cancelled() {
                return None;
            }
            let paths = {
                let index = index.lock().ok()?;
                if view_cancel.cancelled() {
                    return None;
                }
                index
                    .query_path_list(filter.as_deref(), sort, descending, grouped, 1_000_000)
                    .ok()?
            };
            if health == crate::library_health::HealthFilter::All {
                return Some((paths, Vec::new(), std::collections::HashSet::new()));
            }
            let mut loaded = Vec::with_capacity(paths.len());
            for path in paths {
                if view_cancel.cancelled() {
                    return None;
                }
                loaded.push(load_library_summary(Some(index.clone()), path));
            }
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
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_view_generation != generation
                    || !this.library_view_scope.is_current(view_ticket)
                {
                    return;
                }
                let pending = std::mem::take(&mut this.library_view_fetch);
                let Ok(Some((paths, groups, dup_set))) = result else {
                    this.show_toast("曲库索引查询失败，请重新筛选或扫描曲库", true, cx);
                    return;
                };
                this.set_library_paths(paths);
                if pending == ViewFetch::SelectAll
                    && this.page == Page::Library
                    && !this.editor_open
                    && !this.lyric_editor_open
                    && !this.matching_busy
                    && this.selected_paths.is_empty()
                {
                    this.selected_paths
                        .extend(this.library_paths.iter().cloned());
                }
                this.library_duplicate_groups = groups;
                this.library_duplicate_paths = dup_set;
                this.request_library_indices(
                    0..LIBRARY_PAGE_SIZE.min(this.library_paths.len()),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn request_library_indices(
        &mut self,
        indices: impl Iterator<Item = usize>,
        cx: &mut Context<Self>,
    ) {
        // The fallback already owns all summaries. Never search it for every
        // row in the prefetch window on every frame.
        if !self.library_fallback.is_empty() {
            return;
        }
        let paths = indices
            .filter_map(|i| self.library_paths.get(i))
            .filter(|path| {
                !self.library_cache.contains_key(*path) && !self.library_loading.contains(*path)
            })
            .cloned()
            .collect();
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
        self.commit_library_filter(cx);
        self.ensure_library_view(cx);
        if self.library_view_fetch == ViewFetch::Idle {
            self.selected_paths = self.library_paths.iter().cloned().collect();
        } else {
            self.selected_paths.clear();
            self.library_view_fetch = ViewFetch::SelectAll;
        }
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
        let Some(track) = self.library_track(&path) else {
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
        let (duration_seconds, modified_time, created_time) = (
            track.duration_seconds,
            track.modified_time,
            track.created_time,
        );
        let cover = self.thumbnail_at(
            format!("local:{}:{}", path.display(), modified_time),
            Some(path.clone()),
            None,
            if card_width.is_some() {
                width - 20.
            } else {
                LIBRARY_ROW_COVER
            },
            cx,
        );
        let mut item = ui::components::selectable_card(("library-track", index), selected)
            .relative()
            .min_w_0()
            .overflow_hidden();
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
                .px(px(LIBRARY_ROW_PAD))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(LIBRARY_ROW_GAP))
                .child(
                    div()
                        .id(("library-row-audition", index))
                        .size(px(ui::metrics::CONTROL_H_SM))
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
                            duration_seconds / 60,
                            duration_seconds % 60
                        ))
                        .w(px(48.))
                        .flex_none(),
                    )
                })
                .when(self.workspace_width >= 780., |d| {
                    d.child(label(timestamp(modified_time)).w(px(118.)).flex_none())
                })
                .when(self.workspace_width >= 960., |d| {
                    d.child(label(timestamp(created_time)).w(px(118.)).flex_none())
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
                    this.library_drag_origin = Some((event.position, drag_item.clone()));
                    this.library_drag_active = false;
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.focus_handle.focus(window, cx);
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
            this.focus_handle.focus(window, cx);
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
            .bg(ui::tokens::card())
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
        let menu = ui::components::context_menu("library-context-menu", 228.)
            .children(ui::layout_probe("library-context-menu"))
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
                                ui::components::menu_item(
                                    ("library-context-action", command),
                                    icon,
                                    text,
                                    true,
                                )
                                .when(state.selected == index, |d| d.bg(ui::tokens::subtle()))
                                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                    if let Some(menu) = this.library_menu.as_mut()
                                        && menu.selected != index
                                    {
                                        menu.selected = index;
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.library_menu = None;
                                        this.library_command(&action, window, cx);
                                        cx.notify();
                                    },
                                )),
                            )
                    }),
            );
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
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
        let count = self.library_paths.len();
        let grouped = self.settings.library_group_by_folder;
        let grid = self.settings.library_grid && !grouped;
        let row_left = if grouped { 52. } else { ui::metrics::GUTTER };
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
        let groups = grouped.then(|| {
            self.library_groups
                .get_or_insert_with(|| {
                    std::sync::Arc::new(LibraryGroups::build(
                        &self.library_paths,
                        &self.library_collapsed_folders,
                    ))
                })
                .clone()
        });
        let row_count = groups
            .as_ref()
            .map_or_else(|| count.div_ceil(columns), |groups| groups.len);
        let scroll_y = -f32::from(ScrollHandleOffsetable::offset(&self.scrollers.library).y);
        // A filter or collapse can shrink the list before the scroll handle catches up.
        let first_visible =
            ((scroll_y.max(0.) / row_height) as usize).min(row_count.saturating_sub(1));
        let visible_rows = (self.workspace_height.max(100.) / row_height).ceil() as usize + 2;
        let pad = LIBRARY_PAGE_SIZE / 4;
        if let Some(groups) = &groups {
            let rows = first_visible.saturating_sub(pad)
                ..(first_visible + visible_rows + pad).min(row_count);
            self.request_library_indices(
                rows.filter_map(|row| match groups.row(row)? {
                    LibraryDisplayRow::Tracks(range) => Some(range.start),
                    LibraryDisplayRow::Folder(..) => None,
                }),
                cx,
            );
        } else {
            let start = (first_visible * columns).saturating_sub(pad);
            let end = (start + LIBRARY_PAGE_SIZE).max((first_visible + visible_rows) * columns);
            self.request_library_indices(start..end.min(count), cx);
        }
        let view = cx.entity().downgrade();
        let list = uniform_list("library-tracks", row_count, move |range, _, cx| {
            view.update(cx, |this, cx| {
                let group = groups
                    .as_ref()
                    .and_then(|rows| rows.group_range(range.start));
                let y = -f32::from(ScrollHandleOffsetable::offset(&this.scrollers.library).y);
                ui::grouped_rows(range, group, y, row_height, |row, pinned| {
                    match groups
                        .as_ref()
                        .and_then(|rows| rows.row(row))
                        .unwrap_or_else(|| {
                            LibraryDisplayRow::Tracks(track_range(row, columns, count))
                        }) {
                        LibraryDisplayRow::Folder(folder, folder_count) => {
                            let path = folder.clone();
                            let collapsed = this.library_collapsed_folders.contains(folder);
                            let name = folder
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| folder.display().to_string());
                            div()
                                .id(("library-folder-group", row))
                                .when(pinned, |d| {
                                    d.children(ui::layout_probe("library-sticky-folder-group"))
                                })
                                .cursor_pointer()
                                .w_full()
                                .h(px(LIBRARY_GROUP_ROW_HEIGHT))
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
                                .child(ui::icon("folder", 16., ui::tokens::accent()))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name),
                                )
                                .child(label(format!("{} 首", folder_count)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_library_folder(&path, row);
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                        LibraryDisplayRow::Tracks(row_tracks) => {
                            let mut line = div()
                                .w_full()
                                .pl(px(row_left))
                                .pr(px(ui::metrics::GUTTER))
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
                            for index in row_tracks.clone() {
                                line = line.child(this.library_item(
                                    index,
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
                    }
                })
            })
            .unwrap_or_default()
        })
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
        .size_full()
        .track_scroll(&self.scrollers.library);
        let list = ui::list_viewport(
            &self.scrollers.library_motion,
            &self.scrollers.library_bar,
            &self.scrollers.library,
            Some("library-list"),
            None,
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
                        && let Some((origin, pressed)) = this.library_drag_origin.as_ref()
                    {
                        let dx = f32::from(event.position.x - origin.x);
                        let dy = f32::from(event.position.y - origin.y);
                        if dx * dx + dy * dy >= 49.0 {
                            let paths = if this.selected_paths.len() > 1
                                && this.selected_paths.contains(pressed)
                            {
                                this.library_paths
                                    .iter()
                                    .filter(|path| this.selected_paths.contains(*path))
                                    .cloned()
                                    .collect()
                            } else {
                                vec![pressed.clone()]
                            };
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
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex_basis(px(150.))
                                        .max_w(px(420.))
                                        .min_w(px(150.))
                                        .relative()
                                        .children(ui::layout_probe("library-filter-input"))
                                        .child(
                                            ui::form_input(&self.library_filter).prefix(ui::icon(
                                                "search",
                                                16.,
                                                muted(),
                                            )),
                                        ),
                                )
                                .child(
                                    ui::control_track()
                                        .ml_auto()
                                        .relative()
                                        .children(ui::layout_probe("library-tools"))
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
                                            .size(px(LIBRARY_TOOL_SIZE))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.settings.library_group_by_folder =
                                                        !this.settings.library_group_by_folder;
                                                    this.library_collapsed_folders.clear();
                                                    this.library_groups = None;
                                                    this.scrollers
                                                        .library
                                                        .scroll_to_item(0, ScrollStrategy::Top);
                                                    this.persist_view_preferences(cx);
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
                                            .size(px(LIBRARY_TOOL_SIZE))
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.library_batch = !this.library_batch;
                                                    this.focus_handle.focus(window, cx);
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .child(self.library_health_menu())
                                        .child(self.library_sort_menu()),
                                )
                                .child(
                                    ui::control_track()
                                        .relative()
                                        .children(ui::layout_probe("library-views"))
                                        .children(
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
                                                    .size(px(LIBRARY_TOOL_SIZE))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.settings.library_grid = on;
                                                        if on {
                                                            this.settings.library_group_by_folder =
                                                                false;
                                                        }
                                                        this.scrollers
                                                            .library
                                                            .scroll_to_item(0, ScrollStrategy::Top);
                                                        this.persist_view_preferences(cx);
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
                                        .overflow_y_scrollbar(),
                                ),
                            )
                        }),
                )
                .when(!grid && count > 0, |d| {
                    d.child(
                        // Align with the text inside each bordered card, past the play button and cover.
                        div()
                            .pl(px(row_left
                                + 1.
                                + LIBRARY_ROW_PAD
                                + ui::metrics::CONTROL_H_SM
                                + LIBRARY_ROW_COVER
                                + 2. * LIBRARY_ROW_GAP))
                            .pr(px(ui::metrics::GUTTER + 1. + LIBRARY_ROW_PAD))
                            .pb(px(8.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(LIBRARY_ROW_GAP))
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
                    .h_full()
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
                        ui::components::scroll_area(
                            "match-report-scroll",
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .pl(px(16.))
                                .pr(px(22.))
                                .py(px(8.))
                                .relative()
                                .children(ui::layout_probe("match-report-content"))
                                .children(rows),
                        )
                        .relative()
                        .children(ui::layout_probe("match-report-viewport")),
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
                    .h_full()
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
                        ui::components::scroll_area(
                            "library-folders-scroll",
                            self.library_folder_preferences(cx)
                                .relative()
                                .children(ui::layout_probe("library-folders-content"))
                                .pl(px(20.))
                                .pr(px(26.))
                                .py(px(16.)),
                        )
                        .relative()
                        .children(ui::layout_probe("library-folders-viewport")),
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
        if let Some(pending) = &mut self.library_opening_drops {
            pending.extend(dropped);
            return;
        }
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
            self.settings.sync_library_folder_fields();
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
        LibraryDisplayRow, LibraryGroups, grid_geometry, track_range, trim_library_cache_map,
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
    fn grid_and_collapsed_groups_tolerate_stale_scroll_offsets() {
        assert_eq!(track_range(1, 3, 5), 3..5);
        assert_eq!(track_range(usize::MAX, 3, 5), 5..5);
        let rows = LibraryGroups::build(
            &["a/1", "a/2", "b/3"].map(PathBuf::from),
            &[PathBuf::from("a")].into(),
        );
        assert_eq!(rows.len, 3);
        assert!(matches!(rows.row(1), Some(LibraryDisplayRow::Folder(_, 1))));
        assert!(matches!(rows.row(2), Some(LibraryDisplayRow::Tracks(range)) if range == (2..3)));
        assert!(rows.row(50_000).is_none());
        assert_eq!(rows.group_range(0), Some(0..1));
        assert_eq!(rows.group_range(1), Some(1..3));
        assert_eq!(rows.group_range(50_000), None);
        assert!(LibraryGroups::default().row(0).is_none());
    }

    #[test]
    fn sticky_folder_tracks_the_top_visible_group() {
        let rows = LibraryGroups::build(
            &["album-a/1", "album-b/3", "album-a/2"].map(PathBuf::from),
            &Default::default(),
        );
        assert!(matches!(rows.row(2), Some(LibraryDisplayRow::Tracks(range)) if range == (2..3)));
        assert_eq!(rows.group_range(0), Some(0..3));
        assert_eq!(rows.group_range(2), Some(0..3));
        assert_eq!(rows.group_range(3), Some(3..5));
        assert_eq!(rows.group_range(4), Some(3..5));
        assert_eq!(rows.group_range(5), None);
        assert!(
            matches!(rows.row(3), Some(LibraryDisplayRow::Folder(path, 1)) if path == &PathBuf::from("album-b"))
        );
    }
}
