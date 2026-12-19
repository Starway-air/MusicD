#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod actions;
mod atomic_file;
mod audio_analysis;
mod audition;
mod backdrop;
mod calibration;
mod code_editor;
mod command_palette;
mod domain;
mod download;
mod edit_journal;
mod extra_sources;
mod file_actions;
mod folder_dialog;
mod http;
mod index;
mod layout;
mod library;
mod library_health;
mod library_workspace;
mod lyric_advanced;
mod lyric_postprocess;
mod lyric_timeline;
mod lyric_workspace;
mod lyrics;
mod matching;
mod ordering;
mod overlays;
mod packages;
mod plugins;
mod preferences;
mod profile;
mod provider;
mod qrc;
mod queue_store;
mod search_order;
mod selection;
mod settings;
mod single_instance;
#[cfg(debug_assertions)]
mod smoke;
mod smooth_scroll;
mod source_filter;
mod sources;
mod syllables;
mod tag_sources;
mod tag_workspace;
mod task;
mod thumbnails;
mod tray;
mod ttml_editor;
mod ui;
mod update;
mod version;
mod watcher;
#[cfg(test)]
#[path = "../../../vendor/gpui-component/src/input/wheel.rs"]
mod wheel_boundary_tests;
mod workbench;
mod workbench_actions;
mod workspace;

use domain::Song;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, Subscription, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_component::input::InputState;
use provider::ChkszProvider;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::runtime::Runtime;

pub(crate) type WrappedInputState = gpui_component::input::TextareaState;

pub(crate) enum PluginConfigInput {
    Single(Entity<InputState>),
    Textarea(Entity<WrappedInputState>),
}

impl PluginConfigInput {
    pub(crate) fn value(&self, cx: &App) -> String {
        match self {
            Self::Single(input) => input.read(cx).value().to_string(),
            Self::Textarea(input) => input.read(cx).value().to_string(),
        }
    }

    pub(crate) fn set_value(&self, value: String, window: &mut Window, cx: &mut App) {
        match self {
            Self::Single(input) => input.update(cx, |state, cx| state.set_value(value, window, cx)),
            Self::Textarea(input) => {
                input.update(cx, |state, cx| state.set_value(value, window, cx))
            }
        }
    }

    pub(crate) fn set_masked(&self, masked: bool, window: &mut Window, cx: &mut App) {
        if let Self::Single(input) = self {
            input.update(cx, |state, cx| state.set_masked(masked, window, cx));
        }
    }

    pub(crate) fn render(&self) -> AnyElement {
        match self {
            Self::Single(input) => gpui_component::input::TextInput::new(input).into_any_element(),
            Self::Textarea(input) => {
                gpui_component::input::TextInput::new(input).into_any_element()
            }
        }
    }
}

static DARK_MODE: AtomicBool = AtomicBool::new(false);

fn theme_color(light: u32, dark: u32) -> gpui::Rgba {
    ui::tokens::theme_color(light, dark).into()
}

fn theme_rgba(light: u32, dark: u32) -> gpui::Rgba {
    ui::tokens::theme_rgba(light, dark).into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Queue,
    Library,
    Workbench,
    Settings,
}

#[derive(Clone)]
enum AuditionQueueEntry {
    Local(std::path::PathBuf),
    Search(Song),
}

fn audition_progress(position: u64, start: u64, end: u64) -> f32 {
    (position.saturating_sub(start) as f32 / end.saturating_sub(start).max(1) as f32).clamp(0., 1.)
}

fn audition_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|character| match character {
            ' ' | '\t' => 0.35,
            'i' | 'l' | 'I' | '.' | ',' | '\'' | '!' | ':' | ';' => 0.40,
            'm' | 'w' | 'M' | 'W' => 0.96,
            c if c.is_ascii_uppercase() => 0.72,
            c if c.is_ascii() => 0.62,
            _ => 1.12,
        })
        .sum::<f32>()
        * font_size
}

fn audition_marquee(
    text: &str,
    font_size: f32,
    slot_width: f32,
    progress: f32,
    animations: bool,
) -> gpui::Div {
    let viewport = gpui::div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .text_size(px(font_size));
    let text_width = audition_text_width(text, font_size);
    let overflow = (text_width + 6. - slot_width).max(0.);
    if !animations {
        return viewport
            .flex()
            .items_center()
            .when(overflow == 0., |d| d.justify_center())
            .child(
                gpui::div()
                    .min_w_0()
                    .when(overflow > 0., |d| d.w_full().truncate())
                    .when(overflow == 0., |d| d.flex_none().whitespace_nowrap())
                    .child(text.to_owned()),
            );
    }
    if overflow <= 0. {
        return viewport.flex().items_center().justify_center().child(
            gpui::div()
                .flex_none()
                .whitespace_nowrap()
                .child(text.to_owned()),
        );
    }
    let offset = overflow * ((progress - 0.12) / 0.76).clamp(0., 1.);
    viewport.flex().items_center().child(
        gpui::div()
            .flex_none()
            .whitespace_nowrap()
            .ml(px(-offset))
            .child(text.to_owned()),
    )
}

struct MusicDesk {
    #[cfg(target_os = "windows")]
    tray: Option<tray::Tray>,
    focus_handle: gpui::FocusHandle,
    search_input: Entity<InputState>,
    plugin_rename: Entity<crate::WrappedInputState>,
    plugin_package_rename_input: Entity<crate::WrappedInputState>,
    plugin_editing_package: Option<String>,
    plugin_config: Entity<crate::WrappedInputState>,
    plugin_config_baseline: serde_json::Value,
    plugin_field_inputs: HashMap<String, PluginConfigInput>,
    plugin_secret_visible: std::collections::HashSet<String>,
    plugin_show_raw_json: bool,
    plugin_interval: Entity<InputState>,
    plugin_subscription: Entity<crate::WrappedInputState>,
    pref_download_concurrency_input: Entity<InputState>,
    pref_download_connections_input: Entity<InputState>,
    pref_filename_template_input: Entity<crate::WrappedInputState>,
    pref_match_concurrency_input: Entity<InputState>,
    pref_workbench_threads_input: Entity<InputState>,
    pref_download_show_advanced: bool,
    plugin_busy: bool,
    package_import_busy: bool,
    package_ui: packages::ui::PackageUiState,
    plugin_selected_group: Option<String>,
    plugin_selected: Option<String>,
    source_order_selected: HashMap<&'static str, std::collections::HashSet<String>>,
    source_order_anchor: HashMap<&'static str, String>,
    source_context_menu: Option<plugins::ui::SourceContextMenu>,
    ai_key_visible: bool,
    lrcshare_input: Entity<InputState>,
    title_input: Entity<crate::WrappedInputState>,
    artist_input: Entity<crate::WrappedInputState>,
    album_input: Entity<crate::WrappedInputState>,
    lyrics_input: Entity<crate::WrappedInputState>,
    runtime: Arc<Runtime>,
    api_key: Option<String>,
    page: Page,
    results: Vec<Song>,

    quality_by_song: HashMap<String, String>,
    /// Ordered, filtered paths of every track currently in the library view.
    /// Metadata summaries live in `library_cache` (a bounded page window) or,
    /// when the SQLite index is unavailable, in `library_fallback`.
    library_paths: Vec<std::path::PathBuf>,
    library_cache: HashMap<std::path::PathBuf, library::LibraryTrack>,
    library_cache_order: std::collections::VecDeque<std::path::PathBuf>,
    library_fallback: Vec<library::LibraryTrack>,
    library_loading: std::collections::HashSet<std::path::PathBuf>,
    library_view_generation: u64,
    library_view_signature: Option<library_workspace::LibraryViewSignature>,
    library_health_filter: library_health::HealthFilter,
    library_duplicate_paths: std::collections::HashSet<std::path::PathBuf>,
    library_duplicate_groups: Vec<library_health::DuplicateGroup>,
    lossless_check_result: Option<(std::path::PathBuf, audio_analysis::LosslessCheckReport)>,
    command_palette_input: Entity<InputState>,
    workbench_state: workbench::WorkbenchState,
    workbench_triggers: workbench::triggers::TriggerStore,
    workbench_draft: Option<workbench::draft::DraftSession>,
    workbench_page: workbench::home::WorkbenchPage,
    workbench_chat_open: bool,
    workbench_flow_show_inputs: bool,
    workbench_action_filter: Entity<InputState>,
    workbench_ai: workbench::assistant::AssistantState,
    workbench_selected: Option<String>,
    workbench_selected_step: Option<String>,
    workbench_selected_assets: std::collections::HashSet<std::path::PathBuf>,
    workbench_selection_anchor: Option<std::path::PathBuf>,
    workbench_asset_sort: workbench::WorkbenchAssetSort,
    workbench_asset_sort_descending: bool,
    workbench_asset_metadata: HashMap<std::path::PathBuf, (u64, u64)>,
    workbench_metadata_loading: bool,
    workbench_metadata_refresh_pending: bool,
    workbench_collapsed_groups: std::collections::HashSet<String>,
    library_folder_collapsed: std::collections::HashSet<std::path::PathBuf>,

    workbench_pending_action_import: Option<workbench::PendingActionImport>,
    workbench_pending_flow_import: Option<workbench::WorkflowBundle>,
    workbench_run_dialog: Option<workbench::RunDialog>,
    workbench_action_selected_id: Option<String>,
    workbench_action_tab: Option<workbench::action_catalog::DesignTab>,
    workbench_action_target: workbench::ActionTarget,
    workbench_action_kind: workbench::ImplementationKind,
    workbench_action_capabilities: Vec<String>,
    workbench_action_name_input: Entity<crate::WrappedInputState>,
    workbench_action_template_input: Entity<crate::WrappedInputState>,
    workbench_action_script_input: Entity<InputState>,
    workbench_action_input_rows: Vec<workbench::ActionInputEditor>,
    workbench_flow_input_rows: Vec<workbench::ActionInputEditor>,
    workbench_name_input: Entity<crate::WrappedInputState>,
    workbench_parallelism_input: Entity<InputState>,
    workbench_parameter_input: Entity<InputState>,
    workbench_parameter_inputs: HashMap<String, Entity<crate::WrappedInputState>>,
    workbench_action_manifest_input: Entity<InputState>,
    workbench_action_test_result: String,
    workbench_busy: bool,
    workbench_running_actions: HashMap<String, workbench::RunResources>,
    pub(crate) workbench_ui: workbench::WorkbenchUiState,
    selected_library_path: Option<std::path::PathBuf>,
    library_fields: [bool; 22],
    extra_tag_inputs: [Entity<crate::WrappedInputState>; 17],
    downloads: Vec<download::QueueItem>,
    download_manager: Arc<download::DownloadManager>,
    selected_search: Option<usize>,
    scrollers: workspace::Scrollers,
    previews: HashMap<String, workspace::QualityPreview>,
    search_busy: bool,
    search_scope: task::TaskScope,
    search_source_filter: source_filter::SourceFilter,
    match_source_filter: source_filter::SourceFilter,
    search_source_menu_open: bool,
    match_source_menu_open: bool,
    search_query: String,
    selection_anchor: Option<std::path::PathBuf>,

    overlays: overlays::OverlayStack,
    cover_zoom: f32,
    cover_scroll: gpui::ScrollHandle,
    thumbnail_cache: thumbnails::ThumbnailCache,
    thumbnail_dimensions: HashMap<String, (u32, u32)>,
    thumbnail_loading: std::collections::HashSet<String>,
    selected_paths: std::collections::HashSet<std::path::PathBuf>,
    library_filter: Entity<InputState>,
    library_busy: bool,

    folder_dialog_open: bool,
    directory_watch: HashMap<std::path::PathBuf, watcher::DirectoryWatch>,
    library_scanner: Arc<std::sync::Mutex<watcher::Scanner>>,
    library_index: Option<index::SharedIndex>,
    matching_busy: bool,
    match_done: usize,
    match_total: usize,
    match_success: usize,
    match_report: Option<actions::MatchReport>,
    candidate_searching: bool,
    candidate_scope: task::TaskScope,
    match_cancel: Arc<AtomicBool>,
    match_candidates: Vec<matching::Candidate>,
    match_candidates_all: Vec<matching::Candidate>,
    candidate_path: Option<std::path::PathBuf>,
    match_query: Entity<InputState>,
    editor_open: bool,
    editor_matching: bool,
    match_scope: workspace::MatchScope,
    chosen_candidate: Option<usize>,
    field_sources: [Option<String>; 22],
    draft_matched_values: [Option<String>; 22],
    draft_force_fields: [bool; 22],
    draft_cover: Option<Arc<Vec<u8>>>,
    draft_original_cover: Option<Arc<Vec<u8>>>,
    draft_cover_dimensions: Option<(u32, u32)>,
    draft_cover_image: Option<Arc<gpui::Image>>,
    compact_layout: bool,
    library_batch: bool,
    library_collapsed_folders: std::collections::HashSet<std::path::PathBuf>,
    library_menu: Option<library_workspace::LibraryMenu>,
    library_drag_origin: Option<(gpui::Point<gpui::Pixels>, Vec<std::path::PathBuf>)>,
    library_drag_active: bool,
    workspace_width: f32,
    workspace_height: f32,
    sidebar_drag: bool,
    sidebar_actual_width: f32,
    show_candidates: bool,
    lyric_mode: lyrics::Mode,
    lyric_structure_inputs: [Entity<crate::WrappedInputState>; 9],
    lyric_structure_node: usize,
    lyric_calibration: calibration::Session,
    calibration_cancel: Arc<AtomicBool>,
    calibration_generation: u64,
    lyric_editor_open: bool,
    _input_subscriptions: Vec<Subscription>,
    lyric_document: lyrics::Document,
    lyric_line_id: Option<lyrics::LineId>,
    lyric_word_line: Option<lyrics::LineId>,
    lyric_line: usize,
    lyric_text: Entity<crate::WrappedInputState>,
    lyric_time: Entity<crate::WrappedInputState>,
    lyric_end: Entity<crate::WrappedInputState>,
    lyric_translation: Entity<crate::WrappedInputState>,
    lyric_romanization: Entity<crate::WrappedInputState>,
    lyric_voice: Entity<crate::WrappedInputState>,
    lyric_word_start: Entity<crate::WrappedInputState>,
    lyric_word_end: Entity<crate::WrappedInputState>,
    lyric_word_text: Entity<crate::WrappedInputState>,
    lyric_offset: Entity<crate::WrappedInputState>,
    lyric_word: usize,
    lyric_selection: std::collections::BTreeSet<usize>,
    lyric_output: lyrics::Output,
    lyric_speed: f32,
    lyric_latency: i64,
    lyric_word_capture: bool,
    lyric_converting: bool,
    lyric_capture_last: Option<(usize, Option<usize>)>,
    lyric_timing_started: Option<(usize, usize)>,
    lyric_output_intent: Option<u8>,

    lyric_analysis: Option<Arc<gpui::Image>>,
    lyric_timeline: lyric_timeline::Timeline,
    lyric_analysis_busy: bool,
    lyric_analysis_cancel: Arc<AtomicBool>,
    lyric_audio_duration: u64,
    lyric_converted: bool,
    lyric_journal: edit_journal::Journal,
    lyric_last_followed_line: Option<usize>,
    audition: audition::AuditionPlayer,
    audition_cancel: Arc<AtomicBool>,
    audition_generation: u64,
    audition_ticker_id: u64,
    audition_error: Option<String>,
    audition_queue: Vec<AuditionQueueEntry>,
    audition_queue_index: Option<usize>,
    audition_loop: audition::AuditionLoopMode,
    audition_scrub_dragging: bool,
    audition_scrub_ratio: Option<f32>,
    audition_volume_dragging: bool,
    audition_volume_menu_open: bool,
    audition_volume_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    audition_play_started: std::time::Instant,
    audition_lyrics_slot_width: std::rc::Rc<std::cell::Cell<f32>>,
    audition_lyrics: lyrics::Document,
    audition_display_lines: Vec<lyrics::Line>,
    audition_lyrics_loading: bool,
    audition_lyric_line_idx: Option<usize>,
    audition_lyric_seq: u64,
    audio_output_devices: Vec<String>,
    audio_devices_loading: bool,
    hide_unplayable_search: bool,
    unplayable_songs: std::collections::HashSet<String>,
    dismissed_plugin_warnings: std::collections::HashSet<String>,
    update_state: update::UpdateState,
    update_cancel: Arc<AtomicBool>,
    update_announced_version: Option<String>,
    update_ready_toast_dismissed: Option<String>,
    watch_attempts: HashMap<std::path::PathBuf, std::time::Instant>,
    watch_report: String,

    background_mode: bool,
    toast: Option<String>,
    toast_error: bool,
    toast_started: std::time::Instant,
    toast_generation: u64,
    settings_status: String,
    status: String,
    settings: settings::AppSettings,
    dark_mode: bool,
    settings_page: preferences::SettingsPage,
    page_before_settings: Page,
    show_licenses: bool,
    changelog_expanded: std::collections::HashSet<String>,
    anim: ui::TransitionState,
    _appearance_subscription: Subscription,
}

impl MusicDesk {
    fn search(&mut self, cx: &mut Context<Self>) {
        let keyword = self.search_input.read(cx).value().to_string();
        let key = self.api_key.clone().unwrap_or_default();
        if !plugins::has_music_search_plugin() {
            self.status = "尚未导入音乐搜索插件，请前往「设置 → 扩展包」导入".into();
            cx.notify();
            return;
        }
        if keyword.trim().is_empty() {
            self.status = "请输入歌名或歌手".into();
            cx.notify();
            return;
        }
        self.previews.clear();
        self.unplayable_songs.clear();
        self.search_query = keyword.clone();
        let sources = self.settings.download_sources.enabled_array();
        let (ticket, token) = self.search_scope.begin();
        self.search_busy = true;
        self.selected_search = None;
        self.status = "正在聚合搜索已启用来源…".into();
        self.results.clear();
        let provider = ChkszProvider::new(key);
        let task = self.runtime.spawn(async move {
            match provider {
                Ok(provider) => provider.search_enabled(&keyword, sources).await,
                Err(error) => Err(error),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if token.cancelled() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if !this.search_scope.is_current(ticket) {
                    return;
                }
                this.search_busy = false;
                match result {
                    Ok(Ok((songs, failures))) => {
                        this.results = songs;
                        this.status = if failures.is_empty() {
                            format!("找到 {} 首歌曲", this.results.len())
                        } else {
                            format!(
                                "找到 {} 首歌曲；{} 个来源不可用",
                                this.results.len(),
                                failures.len()
                            )
                        };
                        this.probe_search_source_health(ticket, cx);
                    }
                    Ok(Err(error)) => this.status = error.to_string(),
                    Err(_) => this.status = "搜索任务异常退出".into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Loads the full metadata (lyrics, extended tags) for the selected file.
    ///
    /// The library list only keeps summaries; the editor and lyric panel need the
    /// heavy fields, so they are read once per selection and folded back into the
    /// in-memory row.
    fn load_full_track_metadata(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self
            .runtime
            .spawn_blocking(move || library::read_track(&path));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(full)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.selected_library_path.as_ref() != Some(&full.path) {
                    return;
                }
                let metadata = full.metadata.clone();
                this.insert_library_cache(full);
                if this.lyric_document.lines.is_empty()
                    && !metadata.lyrics.is_empty()
                    && this.lyrics_input.read(cx).value().trim().is_empty()
                {
                    this.lyric_document = lyrics::Document::parse(&metadata.lyrics);
                    this.lyrics_input.update(cx, |state, cx| {
                        state.set_value(metadata.lyrics.clone(), window, cx)
                    });
                }
                for (input, field) in this
                    .extra_tag_inputs
                    .iter()
                    .zip(library::MetadataField::EXTRA_INPUTS)
                {
                    if !input.read(cx).value().trim().is_empty() {
                        continue;
                    }
                    let value = field.value(&metadata).to_owned();
                    if !value.is_empty() {
                        input.update(cx, |state, cx| state.set_value(value, window, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn select_library_track(
        &mut self,
        track: library::LibraryTrack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lyric_editor_open = false;
        self.lyric_last_followed_line = None;
        self.audition.set_speed(1.0);
        self.candidate_scope.cancel();
        self.candidate_searching = false;
        self.match_candidates.clear();
        self.match_candidates_all.clear();
        self.match_source_menu_open = false;
        self.chosen_candidate = None;
        self.field_sources = std::array::from_fn(|_| None);
        self.draft_matched_values = std::array::from_fn(|_| None);
        self.draft_force_fields = [false; 22];
        self.set_draft_cover(None);
        self.draft_original_cover = None;
        self.candidate_path = None;
        *self.scrollers.lyric_layout.borrow_mut() = None;
        self.lyric_document = lyrics::Document::parse(&track.metadata.lyrics);
        self.lyric_converted = false;
        self.lyric_journal.clear();
        self.lyric_mode = lyrics::Mode::Preview;
        self.cancel_lyric_calibration();
        self.close_overlay(crate::overlays::Overlay::Calibration, cx);
        self.lyric_structure_node = 0;
        self.lyric_analysis_cancel.store(true, Ordering::Relaxed);
        self.lyric_analysis = None;
        self.lyric_timeline = Default::default();
        self.lyric_selection.clear();
        self.lyric_word = 0;
        self.lyric_output_intent = None;
        self.lyric_capture_last = None;
        self.lyric_timing_started = None;
        self.selected_library_path = Some(track.path.clone());
        let cover_path = track.path.clone();
        let task = self
            .runtime
            .spawn_blocking(move || library::read_cover(&cover_path));
        let selected = track.path.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.selected_library_path.as_ref() == Some(&selected)
                    && this.field_sources[8].is_none()
                    && this.draft_cover.is_none()
                {
                    let cover = result.ok().and_then(Result::ok).flatten();
                    this.draft_original_cover = cover.clone();
                    this.set_draft_cover(cover);
                    cx.notify();
                }
            });
        })
        .detach();
        let metadata = track.metadata;
        for (input, value) in self
            .extra_tag_inputs
            .iter()
            .zip(library::MetadataField::EXTRA_INPUTS.map(|f| f.value(&metadata).to_owned()))
        {
            input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
        }
        self.title_input.update(cx, |state, cx| {
            state.set_value(metadata.title, window, cx);
        });
        self.artist_input.update(cx, |state, cx| {
            state.set_value(metadata.artist, window, cx);
        });
        self.album_input.update(cx, |state, cx| {
            state.set_value(metadata.album, window, cx);
        });
        self.lyrics_input.update(cx, |state, cx| {
            state.set_value(metadata.lyrics, window, cx);
        });
        // The list keeps summaries; pull lyrics and extended tags for this file.
        self.load_full_track_metadata(track.path.clone(), window, cx);
        cx.notify();
    }
}

impl MusicDesk {
    fn song_source_enabled(&self, song: &Song) -> bool {
        if plugins::is_plugin(song) {
            plugins::song_music_enabled(song)
        } else {
            match sources::download_index(song.platform) {
                Some(index) => self.settings.download_sources.enabled(index),
                None => true,
            }
        }
    }

    pub(crate) fn is_auditioning_key(&self, key: &str) -> bool {
        let snap = self.audition.snapshot();
        if let Some(track) = snap.track
            && track.key == key
        {
            return matches!(snap.status, audition::AuditionStatus::Playing);
        }
        false
    }

    pub(crate) fn disable_unhealthy_plugin(
        &mut self,
        plugin_id: String,
        sub_source_code: Option<String>,
        health_key: String,
        plugin_name: String,
        cx: &mut Context<Self>,
    ) {
        let result = if let Some(code) = sub_source_code.as_deref() {
            plugins::disable_plugin_sub_source(&plugin_id, code)
        } else {
            plugins::disable_plugin(&plugin_id)
        };
        match result {
            Ok(()) => {
                self.dismissed_plugin_warnings.remove(&health_key);
                if sub_source_code.is_none() {
                    self.dismissed_plugin_warnings.remove(&plugin_id);
                }
                let kind_label = if sub_source_code.is_some() {
                    "失效子音源"
                } else {
                    "失效音源"
                };
                self.show_toast(&format!("已禁用{kind_label}「{plugin_name}」"), false, cx);
            }
            Err(err) => {
                self.show_toast(&format!("禁用失败：{err:#}"), true, cx);
            }
        }
        cx.notify();
    }

    fn probe_search_source_health(&mut self, ticket: task::Ticket, cx: &mut Context<Self>) {
        let mut seen_sources = std::collections::HashSet::new();
        let mut samples: Vec<Song> = Vec::new();
        for song in &self.results {
            if !plugins::is_plugin(song) {
                continue;
            }
            let key = plugins::song_download_source_key(song);
            if seen_sources.insert(key) {
                samples.push(song.clone());
            }
        }
        if samples.is_empty() {
            return;
        }
        let key = self.api_key.clone().unwrap_or_default();
        let token = self.search_scope.token();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.runtime.spawn(async move {
            use futures_util::{StreamExt, stream};
            let Ok(provider) = ChkszProvider::new(key) else {
                return;
            };
            let provider = &provider;
            let mut tasks = stream::iter(samples)
                .map(|song| async move {
                    let supported = plugins::bridge::supported_qualities(&song);
                    let mut tiers: Vec<String> = Vec::new();
                    let pref = default_quality(&song);
                    tiers.push(pref);
                    for fallback in ["320k", "128k", "flac"] {
                        if supported.iter().any(|q| q.id.as_ref() == fallback)
                            && !tiers.iter().any(|t| t == fallback)
                        {
                            tiers.push(fallback.to_owned());
                        }
                    }
                    let probe_tiers: Vec<String> = tiers.into_iter().take(2).collect();
                    let mut results = Vec::new();
                    let mut any_ok = false;
                    for q in probe_tiers {
                        let res = provider.resolve(&song, &q).await;
                        match res {
                            Ok(desc) => {
                                any_ok = true;
                                results.push((
                                    q,
                                    workspace::QualityPreview::Ready {
                                        size: desc.size_bytes,
                                        descriptor: Box::new(desc),
                                        size_loading: false,
                                        at: std::time::Instant::now(),
                                    },
                                ));
                                break;
                            }
                            Err(err) => {
                                let preview =
                                    if err.downcast_ref::<provider::QualityUnavailable>().is_some()
                                    {
                                        workspace::QualityPreview::Unavailable(err.to_string())
                                    } else {
                                        workspace::QualityPreview::Error(err.to_string())
                                    };
                                results.push((q, preview));
                            }
                        }
                    }
                    (song.key(), results, any_ok, supported.len())
                })
                .buffer_unordered(4);
            while let Some(item) = tasks.next().await {
                if tx.send(item).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some((song_key, previews, any_ok, supported_len)) = rx.recv().await {
                if token.cancelled() {
                    break;
                }
                if this
                    .update(cx, |this, cx| {
                        if !this.search_scope.is_current(ticket) {
                            return;
                        }
                        let probed_count = previews.len();
                        for (q, preview) in previews {
                            this.previews.insert(format!("{song_key}:{q}"), preview);
                        }
                        if any_ok {
                            this.unplayable_songs.remove(&song_key);
                        } else if probed_count >= supported_len.min(2) {
                            this.unplayable_songs.insert(song_key);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn lyric_playback(&self) -> Option<&audition::AuditionPlayback> {
        let path = self.selected_library_path.as_deref()?;
        self.audition.playback_for_local(path)
    }

    pub(crate) fn stop_lyric_playback(&mut self) {
        if let Some(path) = self.selected_library_path.as_deref()
            && self.audition.matches_local(path)
        {
            self.reset_audition_request();
            self.audition.stop();
        }
        self.lyric_last_followed_line = None;
    }

    pub(crate) fn stop_audition(&mut self, cx: &mut Context<Self>) {
        self.reset_audition_request();
        self.audition_volume_menu_open = false;
        self.audition_lyrics = Default::default();
        self.audition_display_lines.clear();
        self.audition_lyrics_loading = false;
        self.audition_lyric_line_idx = None;
        self.lyric_last_followed_line = None;
        self.audition.stop();
        cx.notify();
    }

    fn reset_audition_request(&mut self) {
        self.audition_cancel.store(true, Ordering::Relaxed);
        self.audition_generation = self.audition_generation.wrapping_add(1);
        self.audition_error = None;
        self.audition_scrub_dragging = false;
        self.audition_scrub_ratio = None;
        self.audition_volume_dragging = false;
    }

    fn open_audition_in_lyric_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .audition
            .snapshot()
            .track
            .and_then(|track| track.local_path)
        else {
            return;
        };
        if self.selected_library_path.as_ref() == Some(&path) {
            self.open_audition_lyric_track(path, None, window, cx);
        } else if let Some(track) = self.library_track(&path).cloned() {
            self.open_audition_lyric_track(path, Some(track), window, cx);
        } else {
            let generation = self.audition_generation;
            let page = self.page;
            let selected = self.selected_library_path.clone();
            let source_path = path.clone();
            let task = self
                .runtime
                .spawn_blocking(move || library::read_track(&source_path));
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.audition_generation != generation
                        || this.page != page
                        || this.selected_library_path != selected
                    {
                        return;
                    }
                    match result {
                        Ok(Ok(track)) => {
                            this.open_audition_lyric_track(path, Some(track), window, cx)
                        }
                        Ok(Err(error)) => {
                            this.show_toast(&format!("无法打开歌词工作台：{error:#}"), true, cx)
                        }
                        Err(error) => this.show_toast(&format!("读取曲目失败：{error}"), true, cx),
                    }
                });
            })
            .detach();
        }
    }

    fn open_audition_lyric_track(
        &mut self,
        path: std::path::PathBuf,
        track: Option<library::LibraryTrack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.audition.playback_for_local(&path).is_none() {
            return;
        }
        if let Some(track) = track {
            self.select_library_track(track, window, cx);
        } else if !self.lyric_editor_open {
            let mut document = lyrics::Document::parse(&self.lyrics_input.read(cx).value());
            document.carry_ids_from(&self.lyric_document);
            self.lyric_document = document;
        }
        self.selected_paths.clear();
        self.selected_paths.insert(path.clone());
        self.selection_anchor = Some(path);
        self.focus_handle.focus(window, cx);
        self.page = Page::Library;
        self.editor_open = true;
        self.lyric_editor_open = true;
        self.lyric_mode = lyrics::Mode::Preview;
        *self.scrollers.lyric_layout.borrow_mut() = None;
        self.scrollers.lyric_motion.stop();
        self.lyric_last_followed_line = None;
        if self.lyric_document.lines.is_empty()
            && self.lyrics_input.read(cx).value().trim().is_empty()
            && !self.audition_lyrics.lines.is_empty()
        {
            self.replace_lyric_source(
                self.audition_lyrics.render(lyrics::Output::Ttml),
                window,
                cx,
            );
        }
        self.audition.set_speed(self.lyric_speed);
        self.sync_audition_lyric_document();
        if let Some(pos) = self
            .lyric_playback()
            .map(|p| p.sink.get_pos().as_millis() as u64)
        {
            if self.settings.lyric_follow_playback {
                let line = lyrics::playing_line(&self.lyric_document.lines, pos);
                self.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
                self.lyric_last_followed_line = line;
            }
            if matches!(
                self.audition.snapshot().status,
                audition::AuditionStatus::Playing
            ) {
                self.start_audition_ticker(cx);
            }
        }
        cx.notify();
    }

    fn leave_lyric_workspace(&mut self, cx: &mut Context<Self>) {
        self.cancel_lyric_calibration();
        self.close_overlay(crate::overlays::Overlay::Calibration, cx);
        self.lyric_analysis_cancel.store(true, Ordering::Relaxed);
        self.cancel_timeline_drag();
        self.audition.set_speed(1.0);
        self.sync_audition_lyric_document();
        self.lyric_last_followed_line = None;
        cx.notify();
    }

    fn switch_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == Page::Library && self.lyric_editor_open && page != Page::Library {
            self.leave_lyric_workspace(cx);
        }
        self.page = page;
        cx.notify();
    }

    fn sync_audition_lyric_document(&mut self) {
        let snap = self.audition.snapshot();
        if let Some(path) = self.selected_library_path.as_ref()
            && snap
                .track
                .as_ref()
                .and_then(|track| track.local_path.as_ref())
                == Some(path)
        {
            self.set_audition_lyrics(self.lyric_document.clone(), snap.position_ms);
        }
    }

    fn set_audition_lyrics(&mut self, document: lyrics::Document, pos_ms: u64) {
        self.audition_display_lines = lyrics::audition_lines(&document);
        self.audition_lyrics = document;
        self.audition_lyrics_loading = false;
        self.update_audition_lyric_line(pos_ms);
    }

    fn update_audition_lyric_line(&mut self, pos_ms: u64) {
        let current = lyrics::display_line_state(&self.audition_display_lines, pos_ms)
            .map(|(index, _, _)| index);
        if current != self.audition_lyric_line_idx {
            self.audition_lyric_line_idx = current;
            self.audition_lyric_seq = self.audition_lyric_seq.wrapping_add(1);
        }
    }

    fn start_audition_ticker(&mut self, cx: &mut Context<Self>) {
        let generation = self.audition_generation;
        self.audition_ticker_id = self.audition_ticker_id.wrapping_add(1);
        let ticker_id = self.audition_ticker_id;
        let mut interval_ms = 32;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(interval_ms))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.audition_generation != generation
                            || this.audition_ticker_id != ticker_id
                        {
                            return false;
                        }
                        let in_lyric_workbench = this.page == Page::Library
                            && this.lyric_editor_open
                            && this.lyric_playback().is_some();
                        interval_ms = if in_lyric_workbench
                            || (ui::animations_enabled() && !this.audition_lyrics.lines.is_empty())
                        {
                            32
                        } else {
                            120
                        };
                        let snap = this.audition.snapshot();
                        let active = matches!(
                            snap.status,
                            audition::AuditionStatus::Playing | audition::AuditionStatus::Loading
                        );
                        this.update_audition_lyric_line(snap.position_ms);
                        if in_lyric_workbench
                            && matches!(snap.status, audition::AuditionStatus::Playing)
                            && this.settings.lyric_follow_playback
                        {
                            let pos = snap.position_ms;
                            if matches!(
                                this.lyric_mode,
                                lyrics::Mode::Preview
                                    | lyrics::Mode::Lines
                                    | lyrics::Mode::Words
                                    | lyrics::Mode::Timing
                            ) {
                                let current_line =
                                    lyrics::playing_line(&this.lyric_document.lines, pos);
                                if current_line != this.lyric_last_followed_line {
                                    if let Some(i) = current_line {
                                        if this
                                            .lyric_last_followed_line
                                            .is_some_and(|prev| i < prev)
                                        {
                                            this.scrollers.lyric_motion.request_snap(i);
                                        } else {
                                            this.scrollers.lyric_motion.request_reveal(i);
                                        }
                                        this.lyric_last_followed_line = Some(i);
                                    } else if pos < 1500
                                        && this
                                            .lyric_last_followed_line
                                            .is_some_and(|prev| prev > 0)
                                    {
                                        this.scrollers.lyric_motion.request_snap(0);
                                        this.lyric_last_followed_line = None;
                                    }
                                }
                            }
                            this.lyric_timeline.follow(pos, this.lyric_audio_duration);
                        }
                        if snap.finished {
                            if this.audition_loop == audition::AuditionLoopMode::ListLoop
                                && this.audition_queue.len() > 1
                            {
                                this.audition_step(1, cx);
                            } else {
                                this.audition_lyric_line_idx = None;
                                this.audition_lyric_seq = this.audition_lyric_seq.wrapping_add(1);
                                this.lyric_last_followed_line = None;
                                if in_lyric_workbench && this.settings.lyric_follow_playback {
                                    this.scrollers.lyric_motion.request_snap(0);
                                }
                                let task =
                                    this.audition.replay_current(this.audition_cancel.clone());
                                this.complete_audition_load(task, generation, false, cx);
                            }
                            return false;
                        }
                        cx.notify();
                        active && !snap.finished
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn audition_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.audition_queue.len();
        if len == 0 {
            return;
        }
        let current = self.audition_queue_index.unwrap_or(0);
        let next = ((current as isize + delta).rem_euclid(len as isize)) as usize;
        self.audition_queue_index = Some(next);
        match self.audition_queue[next].clone() {
            AuditionQueueEntry::Local(path) => self.play_audition_local_inner(path, None, cx),
            AuditionQueueEntry::Search(song) => self.play_audition_search_inner(song, cx),
        }
    }

    fn load_audition_lyrics_for_local(
        &mut self,
        path: std::path::PathBuf,
        title: String,
        artist: String,
        album: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.audition_lyrics = Default::default();
        self.audition_display_lines.clear();
        self.audition_lyric_line_idx = None;
        self.audition_lyrics_loading = true;
        let api_key = self.api_key.clone().unwrap_or_default();
        let settings = self.settings.clone();
        let task = self.runtime.spawn(async move {
            let path_for_read = path.clone();
            let embedded = tokio::task::spawn_blocking(move || {
                let mut raw = library::read_track(&path_for_read)
                    .ok()
                    .map(|t| t.metadata.lyrics)
                    .unwrap_or_default();
                if raw.trim().is_empty() {
                    let lrc = path_for_read.with_extension("lrc");
                    if let Ok(text) = std::fs::read_to_string(&lrc) {
                        raw = text;
                    }
                }
                raw
            })
            .await
            .unwrap_or_default();
            if !embedded.trim().is_empty() {
                return Some(lyrics::Document::parse(&embedded));
            }
            let provider = ChkszProvider::new(api_key).ok()?;
            let song = Song {
                provider_id: "local",
                platform: "netease",
                source_name: "本地曲库",
                id: String::new(),
                title,
                artist,
                album,
                cover_url: None,
                duration_seconds: None,
            };
            let fetched = matching::best_matching_lyrics(&provider, &song, &settings)
                .await
                .ok()?;
            if fetched.trim().is_empty() {
                None
            } else {
                Some(lyrics::Document::parse(&fetched))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.audition_generation != generation || !this.audition_lyrics_loading {
                    return;
                }
                this.audition_lyrics_loading = false;
                if let Some(doc) = result {
                    let pos = this.audition.snapshot().position_ms;
                    this.set_audition_lyrics(doc, pos);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_audition_lyrics_for_song(
        &mut self,
        song: Song,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.audition_lyrics = Default::default();
        self.audition_display_lines.clear();
        self.audition_lyric_line_idx = None;
        self.audition_lyrics_loading = true;
        let api_key = self.api_key.clone().unwrap_or_default();
        let settings = self.settings.clone();
        let task = self.runtime.spawn(async move {
            let provider = ChkszProvider::new(api_key).ok()?;
            let fetched = matching::best_matching_lyrics(&provider, &song, &settings)
                .await
                .ok()?;
            if fetched.trim().is_empty() {
                None
            } else {
                Some(lyrics::Document::parse(&fetched))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.audition_generation != generation {
                    return;
                }
                this.audition_lyrics_loading = false;
                if let Some(doc) = result {
                    let pos = this.audition.snapshot().position_ms;
                    this.set_audition_lyrics(doc, pos);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn audition_local_track(
        &mut self,
        path: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        let key = format!("local:{}", path.display());
        let snap = self.audition.snapshot();
        if snap.track.as_ref().is_some_and(|t| t.key == key) {
            if snap.status == audition::AuditionStatus::Loading {
                return;
            }
            if matches!(
                snap.status,
                audition::AuditionStatus::Playing | audition::AuditionStatus::Paused
            ) {
                self.audition.toggle_pause();
                if matches!(
                    self.audition.snapshot().status,
                    audition::AuditionStatus::Playing
                ) {
                    self.start_audition_ticker(cx);
                }
                cx.notify();
                return;
            }
        }
        self.set_local_audition_queue(&path);
        self.play_audition_local_inner(path, None, cx);
    }

    fn set_local_audition_queue(&mut self, path: &std::path::Path) {
        let paths: Vec<std::path::PathBuf> = if !self.library_paths.is_empty() {
            self.library_paths.clone()
        } else {
            self.library_fallback
                .iter()
                .map(|t| t.path.clone())
                .collect()
        };
        if !paths.is_empty() {
            self.audition_queue_index = paths.iter().position(|entry| entry == path);
            self.audition_queue = paths.into_iter().map(AuditionQueueEntry::Local).collect();
            if self.audition_queue_index.is_none() {
                self.audition_queue_index = Some(self.audition_queue.len());
                self.audition_queue
                    .push(AuditionQueueEntry::Local(path.to_path_buf()));
            }
        } else {
            self.audition_queue = vec![AuditionQueueEntry::Local(path.to_path_buf())];
            self.audition_queue_index = Some(0);
        }
    }

    fn local_audition_track(&self, path: std::path::PathBuf) -> audition::AuditionTrack {
        let key = format!("local:{}", path.display());
        let track = self.library_track(&path);
        let title = track
            .as_ref()
            .map(|t| t.metadata.title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        let artist = track
            .as_ref()
            .map(|t| t.metadata.artist.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知歌手".into());
        let album = track
            .as_ref()
            .map(|t| t.metadata.album.clone())
            .unwrap_or_default();
        let duration_hint_ms = track
            .as_ref()
            .filter(|t| t.duration_seconds > 0)
            .map(|t| t.duration_seconds * 1000);
        audition::AuditionTrack {
            key,
            title,
            artist,
            album,
            source_label: "本地曲库".into(),
            cover_url: None,
            duration_hint_ms,
            local_path: Some(path),
        }
    }

    fn play_audition_local_inner(
        &mut self,
        path: std::path::PathBuf,
        seek_ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let track = self.local_audition_track(path.clone());
        self.begin_audition_load(track);
        self.audition.set_speed(
            if self.page == Page::Library
                && self.lyric_editor_open
                && self.selected_library_path.as_deref() == Some(path.as_path())
            {
                self.lyric_speed
            } else {
                1.0
            },
        );
        let generation = self.audition_generation;
        let task = self
            .audition
            .open_local(path, seek_ms, self.audition_cancel.clone());
        self.complete_audition_load(task, generation, true, cx);
    }

    pub(crate) fn cancel_lyric_calibration(&mut self) {
        self.calibration_cancel.store(true, Ordering::Relaxed);
        self.calibration_generation = self.calibration_generation.wrapping_add(1);
        let had_calibration = self.lyric_calibration.is_running();
        self.lyric_calibration.stop();
        if had_calibration {
            self.audition.stop();
        }
    }

    pub(crate) fn refresh_audio_output_devices(&mut self, cx: &mut Context<Self>) {
        if self.audio_devices_loading {
            return;
        }
        self.audio_devices_loading = true;
        cx.notify();
        let task = self.runtime.spawn_blocking(lyrics::list_output_devices);
        cx.spawn(async move |this, cx| {
            let devices = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.audio_devices_loading = false;
                this.audio_output_devices = devices;
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_audition_load(&mut self, track: audition::AuditionTrack) {
        self.cancel_lyric_calibration();
        self.reset_audition_request();
        self.audition_cancel = Arc::new(AtomicBool::new(false));
        self.audition.begin_loading(track);
        self.audition_lyrics = Default::default();
        self.audition_display_lines.clear();
        self.audition_lyric_line_idx = None;
        self.audition_lyrics_loading = false;
    }

    fn complete_audition_load(
        &mut self,
        task: anyhow::Result<audition::AudioLoad>,
        generation: u64,
        load_local_lyrics: bool,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.audition_cancel.clone();
        let task = self.runtime.spawn(async move {
            match tokio::time::timeout(std::time::Duration::from_secs(15), task?).await {
                Ok(result) => result?,
                Err(_) => {
                    cancel.store(true, Ordering::Relaxed);
                    anyhow::bail!(
                        "音频加载超时，请前往「设置 → 通用 → 音频输出设备」检查或切换输出设备"
                    )
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|error| Err(error.into()));
            let _ = this.update(cx, |this, cx| {
                if this.audition_generation != generation {
                    return;
                }
                match this.audition.finish_loading(result) {
                    Ok(()) => {
                        this.audition_play_started = std::time::Instant::now();
                        if this.background_mode {
                            this.audition.pause();
                        }
                        let snap = this.audition.snapshot();
                        if load_local_lyrics
                            && let Some(track) = snap.track
                            && let Some(path) = track.local_path
                        {
                            if this.page == Page::Library
                                && this.lyric_editor_open
                                && this.selected_library_path.as_deref() == Some(path.as_path())
                            {
                                this.set_audition_lyrics(
                                    this.lyric_document.clone(),
                                    snap.position_ms,
                                );
                                this.lyric_last_followed_line = None;
                                if this.settings.lyric_follow_playback {
                                    let line = lyrics::playing_line(
                                        &this.lyric_document.lines,
                                        snap.position_ms,
                                    );
                                    this.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
                                }
                            } else {
                                this.load_audition_lyrics_for_local(
                                    path,
                                    track.title,
                                    track.artist,
                                    track.album,
                                    generation,
                                    cx,
                                );
                            }
                        }
                        this.start_audition_ticker(cx);
                    }
                    Err(error) => {
                        this.show_toast(&format!("试听失败：{error:#}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn audition_search_song(&mut self, song: Song, cx: &mut Context<Self>) {
        let key = song.key();
        let snap = self.audition.snapshot();
        if snap.track.as_ref().is_some_and(|t| t.key == key) {
            if snap.status == audition::AuditionStatus::Loading {
                return;
            }
            if matches!(
                snap.status,
                audition::AuditionStatus::Playing | audition::AuditionStatus::Paused
            ) {
                self.audition.toggle_pause();
                if matches!(
                    self.audition.snapshot().status,
                    audition::AuditionStatus::Playing
                ) {
                    self.start_audition_ticker(cx);
                }
                cx.notify();
                return;
            }
        }
        // Build queue from ordered visible search results.
        let ordered = search_order::ordered_indices(
            &self.results,
            &self.settings.download_sources,
            &self.search_source_filter,
            self.settings.search_sort,
            &self.search_query,
        );
        let queue_songs: Vec<Song> = ordered
            .into_iter()
            .filter(|&idx| {
                !self.hide_unplayable_search
                    || !self.unplayable_songs.contains(&self.results[idx].key())
            })
            .map(|idx| self.results[idx].clone())
            .collect();
        if !queue_songs.is_empty() {
            self.audition_queue_index = queue_songs.iter().position(|s| s.key() == key);
            self.audition_queue = queue_songs
                .into_iter()
                .map(AuditionQueueEntry::Search)
                .collect();
            if self.audition_queue_index.is_none() {
                self.audition_queue_index = Some(self.audition_queue.len());
                self.audition_queue
                    .push(AuditionQueueEntry::Search(song.clone()));
            }
        } else {
            self.audition_queue = vec![AuditionQueueEntry::Search(song.clone())];
            self.audition_queue_index = Some(0);
        }
        self.play_audition_search_inner(song, cx);
    }

    fn play_audition_search_inner(&mut self, song: Song, cx: &mut Context<Self>) {
        let key = song.key();
        let track = audition::AuditionTrack {
            key: key.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            source_label: song.source_label(),
            cover_url: song.cover_url.clone(),
            duration_hint_ms: song.duration_seconds.map(|s| s * 1000),
            local_path: None,
        };
        self.begin_audition_load(track);
        self.audition.set_speed(1.0);
        let generation = self.audition_generation;
        let cancel = self.audition_cancel.clone();
        self.load_audition_lyrics_for_song(song.clone(), generation, cx);
        // Reuse already-resolved quality URL if available, otherwise resolve preferred/standard quality.
        let cached_url = self
            .quality_by_song
            .get(&key)
            .and_then(|q| self.previews.get(&format!("{key}:{q}")))
            .and_then(|p| match p {
                workspace::QualityPreview::Ready { descriptor, .. } => {
                    Some((descriptor.url.clone(), descriptor.format.clone()))
                }
                _ => None,
            })
            .or_else(|| {
                plugins::bridge::supported_qualities(&song)
                    .into_iter()
                    .find_map(|q| match self.previews.get(&format!("{key}:{}", q.id)) {
                        Some(workspace::QualityPreview::Ready { descriptor, .. }) => {
                            Some((descriptor.url.clone(), descriptor.format.clone()))
                        }
                        _ => None,
                    })
            });
        let preferred_quality = self
            .quality_by_song
            .get(&key)
            .cloned()
            .unwrap_or_else(|| default_quality(&song));
        let api_key = self.api_key.clone().unwrap_or_default();
        let song_key_for_fail = key.clone();
        let task = self.runtime.spawn(async move {
            let (url, format) = if let Some(pair) = cached_url {
                pair
            } else {
                let provider = ChkszProvider::new(api_key)?;
                let mut candidates = vec![preferred_quality.clone()];
                for q in plugins::bridge::supported_qualities(&song) {
                    if !candidates.iter().any(|c| c == q.id.as_ref()) {
                        candidates.push(q.id.into_owned());
                    }
                }
                // Prefer lighter 320k/128k first if unresolved for fast audition startup.
                candidates.sort_by_key(|q| match q.as_str() {
                    "320k" | "exhigh" => 0,
                    "128k" | "standard" => 1,
                    "192k" => 2,
                    "flac" | "lossless" => 3,
                    _ => 4,
                });
                let mut resolved = None;
                let mut last_err = None;
                for q in candidates {
                    if cancel.load(Ordering::Relaxed) {
                        anyhow::bail!("已取消试听");
                    }
                    match provider.resolve(&song, &q).await {
                        Ok(desc) => {
                            resolved = Some((desc.url, desc.format));
                            break;
                        }
                        Err(err) => last_err = Some(err),
                    }
                }
                match resolved {
                    Some(pair) => pair,
                    None => {
                        return Err(
                            last_err.unwrap_or_else(|| anyhow::anyhow!("暂无可试听的音频地址"))
                        );
                    }
                }
            };
            audition::fetch_stream_to_temp(&url, &format, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.audition_generation != generation {
                    return;
                }
                match result {
                    Ok(Ok(temp_file)) => {
                        this.unplayable_songs.remove(&song_key_for_fail);
                        let task = this
                            .audition
                            .open_cached(temp_file, this.audition_cancel.clone());
                        this.complete_audition_load(task, generation, false, cx);
                    }
                    Ok(Err(err)) => {
                        let msg = format!("{err:#}");
                        let _ = this.audition.finish_loading(Err(err));
                        if !msg.contains("已取消") {
                            this.unplayable_songs.insert(song_key_for_fail);
                            this.audition_error = Some(format!("试听失败：{msg}"));
                            this.show_toast(&format!("试听失败：{msg}"), true, cx);
                        }
                    }
                    Err(error) => {
                        let _ = this.audition.finish_loading(Err(error.into()));
                        this.show_toast("试听任务异常退出", true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn audition_scrub_ratio_from_x(&self, mouse_x: f32) -> f32 {
        let left = if self.settings.sidebar_open {
            self.sidebar_actual_width
        } else {
            0.
        };
        let width = self.workspace_width.max(1.);
        ((mouse_x - left) / width).clamp(0., 1.)
    }

    pub(crate) fn commit_audition_scrub(&mut self, cx: &mut Context<Self>) {
        self.audition_scrub_dragging = false;
        if let Some(ratio) = self.audition_scrub_ratio.take() {
            let snap = self.audition.snapshot();
            let dur_ms = snap
                .duration_ms
                .or_else(|| snap.track.as_ref().and_then(|t| t.duration_hint_ms))
                .unwrap_or(0);
            if dur_ms > 0 {
                let target = ((dur_ms as f64) * (ratio.clamp(0., 1.) as f64))
                    .round()
                    .min(dur_ms.saturating_sub(250) as f64) as u64;
                if self.audition.seek_ms(target).is_ok() {
                    self.update_audition_lyric_line(target);
                    if self.page == Page::Library
                        && self.lyric_editor_open
                        && self.lyric_playback().is_some()
                    {
                        self.lyric_last_followed_line = None;
                        if self.settings.lyric_follow_playback {
                            self.lyric_timeline
                                .follow(target, self.lyric_audio_duration);
                            let line = lyrics::playing_line(&self.lyric_document.lines, target);
                            self.scrollers.lyric_motion.request_snap(line.unwrap_or(0));
                            self.lyric_last_followed_line = line;
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn audition_volume_from_y(&self, mouse_y: f32) -> Option<f32> {
        let bounds = self.audition_volume_bounds.get()?;
        let height = f32::from(bounds.size.height).max(1.);
        let bottom = f32::from(bounds.origin.y) + height;
        Some(((bottom - mouse_y) / height).clamp(0., 1.))
    }

    fn nudge_audition_volume(&mut self, event: &gpui::ScrollEvent, cx: &mut Context<Self>) {
        let dy = f32::from(event.delta.pixel_delta(px(28.)).y);
        if dy.abs() < f32::EPSILON {
            return;
        }
        let step = if dy > 0. { 0.05 } else { -0.05 };
        let next = (self.audition.snapshot().volume + step).clamp(0., 1.);
        self.audition.set_volume(next);
        cx.notify();
    }

    pub(crate) fn render_audition_volume_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        gpui::deferred(
            gpui::div()
                .id("audition-volume-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(gpui::CursorStyle::ResizeUpDown)
                .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        this.audition_volume_dragging = false;
                        cx.notify();
                        return;
                    }
                    if let Some(ratio) = this.audition_volume_from_y(f32::from(event.position.y)) {
                        this.audition.set_volume(ratio);
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.audition_volume_dragging = false;
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.audition_volume_dragging = false;
                        cx.notify();
                    }),
                ),
        )
        .with_priority(4)
    }

    pub(crate) fn render_audition_scrub_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        gpui::deferred(
            gpui::div()
                .id("audition-scrub-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_pointer()
                .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        this.commit_audition_scrub(cx);
                        return;
                    }
                    let ratio = this.audition_scrub_ratio_from_x(f32::from(event.position.x));
                    this.audition_scrub_ratio = Some(ratio);
                    cx.notify();
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.commit_audition_scrub(cx);
                    }),
                )
                .on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.commit_audition_scrub(cx);
                    }),
                ),
        )
        .with_priority(4)
    }

    fn render_audition_lyrics(
        &self,
        pos_ms: u64,
        is_loading: bool,
        slot_width: f32,
    ) -> gpui::AnyElement {
        if is_loading || self.audition_lyrics_loading {
            return gpui::div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .child(
                    gpui::div()
                        .text_size(px(11.5))
                        .text_color(ui::tokens::text_tertiary())
                        .truncate()
                        .child("正在加载歌词…"),
                )
                .into_any_element();
        }
        let lines = &self.audition_display_lines;
        if lines.is_empty() {
            return gpui::div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .child(
                    gpui::div()
                        .text_size(px(11.5))
                        .text_color(ui::tokens::text_tertiary())
                        .truncate()
                        .child("暂无同步歌词"),
                )
                .into_any_element();
        }
        let measured_slot = self.audition_lyrics_slot_width.get();
        let effective_slot_width = if measured_slot > 24. {
            (measured_slot - 8.).max(1.)
        } else {
            slot_width
        };
        let slot_cell = self.audition_lyrics_slot_width.clone();
        let animations = ui::animations_enabled();
        let (primary_el, secondary_text, romanization, progress) =
            if let Some((idx, active, next_idx)) = lyrics::display_line_state(lines, pos_ms) {
                let line = &lines[idx];
                let next = next_idx.and_then(|index| lines.get(index));
                let start = line.time_ms.unwrap_or(pos_ms);
                let next_start = next.and_then(|line| line.time_ms);
                let end = line
                    .end_ms
                    .filter(|end| *end > start)
                    .or(next_start.filter(|end| *end > start))
                    .or_else(|| {
                        line.words
                            .last()
                            .map(|word| word.end.max(word.start))
                            .filter(|end| *end > start)
                    })
                    .unwrap_or_else(|| start.saturating_add(3500));
                let progress = audition_progress(pos_ms, start, end);
                let primary_color = if active {
                    ui::tokens::text()
                } else {
                    ui::tokens::text_secondary()
                };
                let primary = if !line.words.is_empty() {
                    let mut prefix_width = 0.;
                    let mut cursor_width = 0.;
                    let mut words = Vec::with_capacity(line.words.len());
                    for word in &line.words {
                        let word_end = if word.end > word.start {
                            word.end
                        } else {
                            line.end_ms
                                .filter(|end| *end > word.start)
                                .or(next_start.filter(|end| *end > word.start))
                                .unwrap_or_else(|| word.start.saturating_add(600))
                        };
                        let singing = active && pos_ms >= word.start && pos_ms < word_end;
                        let sung = active && pos_ms >= word_end;
                        if animations {
                            let width = audition_text_width(&word.text, 13.);
                            if pos_ms >= word.start {
                                cursor_width = prefix_width
                                    + width * audition_progress(pos_ms, word.start, word_end);
                            }
                            prefix_width += width;
                        }
                        words.push(
                            gpui::div()
                                .flex_none()
                                .text_color(if singing || sung {
                                    ui::tokens::accent()
                                } else {
                                    ui::tokens::text_secondary()
                                })
                                .font_weight(if singing {
                                    gpui::FontWeight::BOLD
                                } else {
                                    gpui::FontWeight::SEMIBOLD
                                })
                                .child(word.text.clone()),
                        );
                    }
                    let overflow = (prefix_width - effective_slot_width).max(0.);
                    let offset = (cursor_width - effective_slot_width * 0.42).clamp(0., overflow);
                    gpui::div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .when(overflow == 0., |d| d.justify_center())
                        .whitespace_nowrap()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .child(
                            gpui::div()
                                .flex()
                                .flex_none()
                                .ml(px(-offset))
                                .children(words),
                        )
                        .into_any_element()
                } else {
                    audition_marquee(&line.text, 13., effective_slot_width, progress, animations)
                        .line_height(px(18.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(primary_color)
                        .into_any_element()
                };
                let secondary = if !line.translation.trim().is_empty() {
                    line.translation.trim().to_owned()
                } else if !line.romanization.trim().is_empty() {
                    String::new()
                } else {
                    next.map(|line| line.text.clone()).unwrap_or_default()
                };
                (primary, secondary, line.romanization.trim(), progress)
            } else {
                let first = lines
                    .iter()
                    .filter_map(|line| Some((line.time_ms?, line.text.as_str())))
                    .min_by_key(|(time, _)| *time)
                    .map(|(_, text)| text)
                    .or_else(|| lines.first().map(|line| line.text.as_str()))
                    .unwrap_or_default();
                (
                    audition_marquee(first, 12.5, effective_slot_width, 0., animations)
                        .line_height(px(18.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(ui::tokens::text_secondary())
                        .into_any_element(),
                    String::new(),
                    "",
                    0.,
                )
            };
        let block = gpui::div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(2.))
            .child(primary_el)
            .when(!secondary_text.is_empty(), |d| {
                d.child(
                    audition_marquee(
                        &secondary_text,
                        11.,
                        effective_slot_width,
                        progress,
                        animations,
                    )
                    .line_height(px(15.))
                    .text_color(ui::tokens::text_tertiary()),
                )
            })
            .when(!romanization.is_empty(), |d| {
                d.child(
                    audition_marquee(
                        romanization,
                        10.,
                        effective_slot_width,
                        progress,
                        animations,
                    )
                    .line_height(px(13.))
                    .text_color(ui::tokens::text_tertiary()),
                )
            });
        let animated = if animations {
            use gpui::AnimationExt;
            let seq = self.audition_lyric_seq as usize;
            block
                .with_animation(
                    ("audition-lyric-alt", seq),
                    gpui::Animation::new(std::time::Duration::from_millis(240))
                        .with_easing(gpui::ease_out_quint()),
                    |el, delta| {
                        el.relative()
                            .top(px((1. - delta) * 6.))
                            .opacity(0.25 + 0.75 * delta)
                    },
                )
                .into_any_element()
        } else {
            block.into_any_element()
        };
        gpui::div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .px(px(4.))
            .relative()
            .child(
                gpui::canvas(
                    move |bounds, _, _| slot_cell.set(f32::from(bounds.size.width)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(ui::layout_probe("audition-lyrics-slot"))
            .flex()
            .flex_col()
            .justify_center()
            .child(animated)
            .into_any_element()
    }

    pub(crate) fn render_audition_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let snap = self.audition.snapshot();
        let error = self.audition_error.clone();
        let track = snap.track.as_ref()?;
        let is_loading = snap.status == audition::AuditionStatus::Loading;
        let is_playing = !is_loading && matches!(snap.status, audition::AuditionStatus::Playing);
        let dur_ms = snap.duration_ms.or(track.duration_hint_ms).unwrap_or(0);
        let live_pos_ms = if is_loading { 0 } else { snap.position_ms };
        let ratio = if let Some(r) = self.audition_scrub_ratio {
            r.clamp(0., 1.)
        } else if dur_ms > 0 {
            (live_pos_ms as f32 / dur_ms as f32).clamp(0., 1.)
        } else {
            0.
        };
        let display_pos_ms = if let Some(r) = self.audition_scrub_ratio {
            ((dur_ms as f64) * (r.clamp(0., 1.) as f64)).round() as u64
        } else {
            live_pos_ms
        };
        let fmt_ms = |ms: u64| {
            let s = ms / 1000;
            format!("{:02}:{:02}", s / 60, s % 60)
        };
        let vol = snap.volume.clamp(0., 1.);
        let muted = vol <= 0.005;
        let vol_dragging = self.audition_volume_dragging;
        let vol_open = self.audition_volume_menu_open;
        let vol_icon = if muted {
            "volume-x"
        } else if vol < 0.5 {
            "volume-1"
        } else {
            "volume-2"
        };
        let vol_percent = (vol * 100.).round() as u32;
        let can_scrub = !is_loading && dur_ms > 0;
        let dragging = self.audition_scrub_dragging;
        let has_queue = self.audition_queue.len() > 1;
        let single_loop = self.audition_loop == audition::AuditionLoopMode::SingleLoop;
        let narrow = self.workspace_width < 580.;
        let compact_controls = self.workspace_width < 650.;
        let show_time = self.workspace_width >= 760.;
        let can_open_lyrics = track.local_path.is_some();
        let in_current_lyric_workbench = self.page == Page::Library
            && self.lyric_editor_open
            && track.local_path.is_some()
            && self.selected_library_path.as_deref() == track.local_path.as_deref();
        let title_width = if narrow {
            124.
        } else if self.compact_layout {
            172.
        } else {
            216.
        };
        let (padding, column_gap, control_gap, icon_size) = if compact_controls {
            (10., 6., 2., 24.)
        } else {
            (16., 10., 4., ui::metrics::CONTROL_H_SM)
        };
        let icon_buttons = 6. + f32::from(u8::from(can_open_lyrics));
        let right_width = icon_buttons * icon_size
            + (icon_buttons - 1.) * control_gap
            + if show_time { 84. + control_gap } else { 0. };
        let lyric_width =
            (self.workspace_width - title_width - right_width - 2. * (padding + column_gap) - 8.)
                .max(1.);
        let vol_bounds_cell = self.audition_volume_bounds.clone();
        let playing_secs = is_playing.then(|| self.audition_play_started.elapsed().as_secs_f32());
        let has_error = error.is_some();
        let track_tip = if track.album.is_empty() {
            format!(
                "{} · {}（{}）",
                track.title, track.artist, track.source_label
            )
        } else {
            format!(
                "{}\n{} · {}（{}）",
                track.title, track.artist, track.album, track.source_label
            )
        };
        let sub_text = if let Some(err) = error {
            err
        } else if is_loading {
            format!("正在缓冲试听… · {}", track.source_label)
        } else {
            format!("{} · {}", track.artist, track.source_label)
        };
        let sub_color = if has_error {
            ui::tokens::danger()
        } else {
            ui::tokens::text_secondary()
        };
        Some(
            gpui::div()
                .id("audition-mini-bar")
                .relative()
                .children(ui::layout_probe("audition-bar"))
                .flex_none()
                .w_full()
                .h(px(62.))
                .bg(ui::tokens::raised())
                .flex()
                .flex_col()
                // Slim top-edge hairline progress bar that thickens smoothly on hover or drag.
                .child(
                    gpui::div()
                        .id("audition-progress-hit")
                        .group("audition-scrub")
                        .relative()
                        .flex_none()
                        .w_full()
                        .h(px(10.))
                        .mt(px(-4.))
                        .flex()
                        .items_center()
                        .when(can_scrub, |d| {
                            d.cursor_pointer().on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let ratio = this
                                        .audition_scrub_ratio_from_x(f32::from(event.position.x));
                                    this.audition_scrub_dragging = true;
                                    this.audition_scrub_ratio = Some(ratio);
                                    cx.notify();
                                }),
                            )
                        })
                        .child(
                            gpui::div()
                                .relative()
                                .w_full()
                                .h(px(if dragging { 6. } else { 2.5 }))
                                .bg(ui::tokens::border())
                                .when(can_scrub && !dragging, |d| {
                                    d.group_hover("audition-scrub", |s| s.h(px(6.)))
                                })
                                .child(
                                    gpui::div()
                                        .h_full()
                                        .w(gpui::relative(ratio))
                                        .bg(ui::tokens::accent()),
                                )
                                .when(can_scrub, |d| {
                                    d.child(
                                        gpui::div()
                                            .absolute()
                                            .top(px(-2.))
                                            .left(gpui::relative(ratio))
                                            .ml(px(-5.))
                                            .size(px(10.))
                                            .rounded_full()
                                            .bg(ui::tokens::accent())
                                            .shadow_sm()
                                            .when(!dragging, |dot| {
                                                dot.opacity(0.).group_hover("audition-scrub", |s| {
                                                    s.opacity(1.)
                                                })
                                            }),
                                    )
                                }),
                        ),
                )
                .child(
                    gpui::div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .px(px(padding))
                        .pb(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(column_gap))
                        .child(
                            gpui::div()
                                .id("audition-track-info")
                                .w(px(title_width))
                                .min_w_0()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .tooltip(move |_, cx| {
                                    let tip = track_tip.clone();
                                    cx.new(|_| gpui_component::tooltip::Tooltip::new(tip))
                                        .into()
                                })
                                .child(ui::overflow_text(
                                    ("audition-track-title", self.audition_generation),
                                    track.title.clone(),
                                    13.,
                                    gpui::FontWeight::MEDIUM,
                                    ui::tokens::text(),
                                    playing_secs,
                                    false,
                                ))
                                .child(ui::overflow_text(
                                    ("audition-track-sub", self.audition_generation),
                                    sub_text,
                                    11.,
                                    gpui::FontWeight::NORMAL,
                                    sub_color,
                                    playing_secs,
                                    false,
                                )),
                        )
                        .child(self.render_audition_lyrics(display_pos_ms, is_loading, lyric_width))
                        .child(
                            gpui::div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(control_gap))
                                .when(show_time, |d| {
                                    d.child(
                                        gpui::div()
                                            .w(px(84.))
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(if dragging {
                                                ui::tokens::accent()
                                            } else {
                                                ui::tokens::text_tertiary()
                                            })
                                            .child(format!(
                                                "{} / {}",
                                                fmt_ms(display_pos_ms),
                                                if dur_ms > 0 {
                                                    fmt_ms(dur_ms)
                                                } else {
                                                    "--:--".into()
                                                }
                                            )),
                                    )
                                })
                                .child(
                                    ui::icon_button("audition-prev", "skip-back", "上一首")
                                        .size(px(icon_size))
                                        .when(!has_queue, |d| d.opacity(0.35).cursor_default())
                                        .when(has_queue, |d| {
                                            d.on_click(cx.listener(|this, _, _, cx| {
                                                this.audition_step(-1, cx);
                                            }))
                                        }),
                                )
                                .child(
                                    ui::icon_button(
                                        "audition-toggle",
                                        if is_playing { "pause" } else { "play" },
                                        if is_playing {
                                            "暂停试听"
                                        } else {
                                            "继续试听"
                                        },
                                    )
                                    .size(px(icon_size))
                                    .when(is_loading, |d| d.opacity(0.4).cursor_default())
                                    .when(!is_loading, |d| {
                                        d.on_click(cx.listener(|this, _, _, cx| {
                                            this.audition.toggle_pause();
                                            if matches!(
                                                this.audition.snapshot().status,
                                                audition::AuditionStatus::Playing
                                            ) {
                                                this.start_audition_ticker(cx);
                                            }
                                            cx.notify();
                                        }))
                                    }),
                                )
                                .child(
                                    ui::icon_button("audition-next", "skip-forward", "下一首")
                                        .size(px(icon_size))
                                        .when(!has_queue, |d| d.opacity(0.35).cursor_default())
                                        .when(has_queue, |d| {
                                            d.on_click(cx.listener(|this, _, _, cx| {
                                                this.audition_step(1, cx);
                                            }))
                                        }),
                                )
                                .child(
                                    ui::icon_button_active(
                                        "audition-loop-mode",
                                        if single_loop { "repeat-1" } else { "repeat" },
                                        if single_loop {
                                            "单曲循环（点击切换为列表循环）"
                                        } else {
                                            "列表循环（点击切换为单曲循环）"
                                        },
                                        single_loop,
                                    )
                                    .size(px(icon_size))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.audition_loop = match this.audition_loop {
                                                audition::AuditionLoopMode::ListLoop => {
                                                    audition::AuditionLoopMode::SingleLoop
                                                }
                                                audition::AuditionLoopMode::SingleLoop => {
                                                    audition::AuditionLoopMode::ListLoop
                                                }
                                            };
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    gpui::div()
                                        .relative()
                                        .flex_none()
                                        .child(
                                            ui::icon_button_active(
                                                "audition-volume-toggle",
                                                vol_icon,
                                                "音量调节（左键展开滑条，右键静音，滚轮微调）",
                                                vol_open,
                                            )
                                            .size(px(icon_size))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.audition_volume_menu_open =
                                                        !this.audition_volume_menu_open;
                                                    cx.notify();
                                                }),
                                            )
                                            .on_mouse_down(
                                                gpui::MouseButton::Right,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.audition.toggle_mute();
                                                    cx.notify();
                                                }),
                                            )
                                            .on_scroll(cx.listener(
                                                |this, event: &gpui::ScrollEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.nudge_audition_volume(event, cx);
                                                },
                                            )),
                                        )
                                        .when(vol_open, |d| {
                                            let pop_w = 44.0_f32;
                                            let track_h = 88.0_f32;
                                            let vol_accent = if muted {
                                                ui::tokens::text_tertiary()
                                            } else {
                                                ui::tokens::accent()
                                            };
                                            d.child(
                                                gpui::div()
                                                    .absolute()
                                                    .size_0()
                                                    .bottom(gpui::relative(1.))
                                                    .left(px((icon_size - pop_w) * 0.5))
                                                    .child(
                                                        gpui::deferred(
                                                            gpui::anchored()
                                                                .anchor(gpui::Anchor::BottomLeft)
                                                                .offset(gpui::point(
                                                                    px(0.),
                                                                    px(-2.),
                                                                ))
                                                                .snap_to_window_with_margin(px(12.))
                                                                .child(
                                                                    gpui::div()
                                                                        .id(
                                                                            "audition-volume-popover",
                                                                        )
                                                                        .w(px(pop_w))
                                                                        .flex()
                                                                        .flex_col()
                                                                        .items_center()
                                                                        .on_mouse_down_out(cx.listener(
                                                                            |this, _, _, cx| {
                                                                                if !this
                                                                                    .audition_volume_dragging
                                                                                {
                                                                                    this.audition_volume_menu_open = false;
                                                                                    cx.notify();
                                                                                }
                                                                            },
                                                                        ))
                                                                        .on_scroll(cx.listener(
                                                                            |this,
                                                                             event: &gpui::ScrollEvent,
                                                                             _,
                                                                             cx| {
                                                                                cx.stop_propagation();
                                                                                this.nudge_audition_volume(event, cx);
                                                                            },
                                                                        ))
                                                                        .child(
                                                                            gpui::div()
                                                                                .w_full()
                                                                                .rounded(px(10.))
                                                                                .border_1()
                                                                                .border_color(ui::tokens::border())
                                                                                .bg(ui::tokens::raised())
                                                                                .shadow_lg()
                                                                                .flex()
                                                                                .flex_col()
                                                                                .items_center()
                                                                                .child(
                                                                                    gpui::div()
                                                                                        .w_full()
                                                                                        .pt(px(12.))
                                                                                        .pb(px(9.))
                                                                                        .flex()
                                                                                        .justify_center()
                                                                                        .child(
                                                                                            gpui::div()
                                                                                                .id("audition-volume-slider")
                                                                                                .relative()
                                                                                                .w(px(26.))
                                                                                                .h(px(track_h))
                                                                                                .flex()
                                                                                                .justify_center()
                                                                                                .cursor(gpui::CursorStyle::ResizeUpDown)
                                                                                                .child(
                                                                                                    gpui::canvas(
                                                                                                        move |bounds, _, _| {
                                                                                                            vol_bounds_cell.set(Some(bounds))
                                                                                                        },
                                                                                                        |_, _, _, _| {},
                                                                                                    )
                                                                                                    .absolute()
                                                                                                    .inset_0(),
                                                                                                )
                                                                                                .on_mouse_down(
                                                                                                    gpui::MouseButton::Left,
                                                                                                    cx.listener(
                                                                                                        |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                                                            cx.stop_propagation();
                                                                                                            this.audition_volume_dragging = true;
                                                                                                            if let Some(ratio) = this.audition_volume_from_y(f32::from(event.position.y)) {
                                                                                                                this.audition.set_volume(ratio);
                                                                                                            }
                                                                                                            cx.notify();
                                                                                                        },
                                                                                                    ),
                                                                                                )
                                                                                                .child(
                                                                                                    gpui::div()
                                                                                                        .relative()
                                                                                                        .w(px(3.5))
                                                                                                        .h_full()
                                                                                                        .rounded_full()
                                                                                                        .bg(ui::tokens::border())
                                                                                                        .child(
                                                                                                            gpui::div()
                                                                                                                .absolute()
                                                                                                                .bottom_0()
                                                                                                                .left_0()
                                                                                                                .w_full()
                                                                                                                .h(gpui::relative(vol))
                                                                                                                .rounded_full()
                                                                                                                .bg(vol_accent),
                                                                                                        )
                                                                                                        .child(
                                                                                                            gpui::div()
                                                                                                                .absolute()
                                                                                                                .bottom(gpui::relative(vol))
                                                                                                                .left(px(if vol_dragging { -6.25 } else { -5.25 }))
                                                                                                                .mb(px(if vol_dragging { -8. } else { -7. }))
                                                                                                                .size(px(if vol_dragging { 16. } else { 14. }))
                                                                                                                .rounded_full()
                                                                                                                .bg(vol_accent)
                                                                                                                .shadow_sm()
                                                                                                                .flex()
                                                                                                                .items_center()
                                                                                                                .justify_center()
                                                                                                                .child(ui::icon(
                                                                                                                    "plus",
                                                                                                                    8.,
                                                                                                                    ui::tokens::accent_fg(),
                                                                                                                )),
                                                                                                        ),
                                                                                                ),
                                                                                        ),
                                                                                )
                                                                                .child(
                                                                                    gpui::div()
                                                                                        .pb(px(8.))
                                                                                        .text_size(px(11.5))
                                                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                                                        .text_color(ui::tokens::text())
                                                                                        .child(format!("{vol_percent}%")),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            gpui::div()
                                                                                .mt(px(-1.))
                                                                                .child(ui::popover_down_caret()),
                                                                        ),
                                                                ),
                                                        )
                                                        .with_priority(3),
                                                    ),
                                            )
                                        }),
                                )
                                .when(can_open_lyrics, |d| {
                                    d.child(
                                        ui::icon_button_active(
                                            "audition-open-lyrics",
                                            "audio-lines",
                                            if in_current_lyric_workbench {
                                                "已在歌词工作台打开"
                                            } else {
                                                "在歌词工作台打开"
                                            },
                                            in_current_lyric_workbench,
                                        )
                                        .size(px(icon_size))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.open_audition_in_lyric_workspace(window, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    ui::icon_button("audition-close", "x", "关闭试听")
                                        .size(px(icon_size))
                                        .relative()
                                        .children(ui::layout_probe("audition-close"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.stop_audition(cx)),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn start_update_scheduler(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(10))
                .await;
            loop {
                let next_wait_secs = this
                    .update(cx, |this, cx| {
                        if this.settings.auto_update {
                            this.check_app_update(false, cx);
                        }
                        if this.background_mode { 6 * 3600 } else { 3600 }
                    })
                    .ok();
                let Some(wait_secs) = next_wait_secs else {
                    break;
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(wait_secs))
                    .await;
            }
        })
        .detach();
    }

    pub(crate) fn start_package_sync_scheduler(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let runtime = this.update(cx, |this, _| this.runtime.clone()).ok();
                let Some(runtime) = runtime else {
                    break;
                };
                let task = runtime.spawn(packages::update_due_packages(false));
                if let Ok(Ok(summary)) = task.await
                    && summary.updated_items > 0
                {
                    let alive = this
                        .update(cx, |this, cx| {
                            this.workbench_state = workbench::load_state();
                            cx.notify();
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(60))
                    .await;
            }
        })
        .detach();
    }

    pub(crate) fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            update::UpdateState::Checking
                | update::UpdateState::Downloading { .. }
                | update::UpdateState::Ready { .. }
                | update::UpdateState::Installing(_)
                | update::UpdateState::Unsupported
        ) {
            return;
        }
        if manual {
            self.update_state = update::UpdateState::Checking;
            cx.notify();
        }
        let current = env!("CARGO_PKG_VERSION").to_owned();
        let task = self
            .runtime
            .spawn(async move { update::check_latest(&current).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(info))) => {
                        this.update_announced_version = Some(info.version.clone());
                        this.update_state = update::UpdateState::Available(info);
                        // Show the header "更新" pill on automatic check (clicking it starts the
                        // wave-fill download animation); manual check starts downloading right away.
                        if manual {
                            this.download_app_update_internal(true, cx);
                        }
                    }
                    Ok(Ok(None)) => {
                        if !matches!(this.update_state, update::UpdateState::Ready { .. }) {
                            this.update_state = update::UpdateState::Current;
                        }
                    }
                    Ok(Err(err)) => {
                        if manual {
                            this.update_state = update::UpdateState::Failed(format!("{err:#}"));
                        }
                    }
                    Err(_) => {
                        if manual {
                            this.update_state =
                                update::UpdateState::Failed("检查更新任务异常退出".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn download_app_update(&mut self, cx: &mut Context<Self>) {
        self.download_app_update_internal(true, cx);
    }

    fn download_app_update_internal(&mut self, manual: bool, cx: &mut Context<Self>) {
        let update::UpdateState::Available(info) = self.update_state.clone() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        self.update_state = update::UpdateState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: info.size,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
        let info_bg = info.clone();
        let task = self.runtime.spawn(async move {
            update::download_release(&info_bg, cancel, move |got, total| {
                let _ = tx.send((got, total));
            })
            .await
        });
        let info_prog = info.clone();
        cx.spawn(async move |this, cx| {
            let mut last_notify = std::time::Instant::now();
            while let Some((got, total)) = rx.recv().await {
                if last_notify.elapsed() < std::time::Duration::from_millis(120)
                    && (total == 0 || got < total)
                {
                    continue;
                }
                last_notify = std::time::Instant::now();
                let keep = this
                    .update(cx, |this, cx| {
                        if matches!(this.update_state, update::UpdateState::Downloading { .. }) {
                            this.update_state = update::UpdateState::Downloading {
                                info: info_prog.clone(),
                                downloaded: got,
                                total: total.max(info_prog.size),
                            };
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(path)) => {
                        this.update_state = update::UpdateState::Ready {
                            info: info.clone(),
                            path,
                        };
                    }
                    Ok(Err(err)) => {
                        let msg = format!("{err:#}");
                        if msg.contains("已取消") {
                            this.update_state = update::UpdateState::Available(info);
                        } else if manual {
                            this.update_state = update::UpdateState::Failed(msg);
                        } else {
                            this.update_state = update::UpdateState::Available(info);
                        }
                    }
                    Err(_) => {
                        if manual {
                            this.update_state =
                                update::UpdateState::Failed("下载任务异常退出".into());
                        } else {
                            this.update_state = update::UpdateState::Available(info);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn cancel_app_update(&mut self, cx: &mut Context<Self>) {
        self.update_cancel.store(true, Ordering::Relaxed);
        if let update::UpdateState::Downloading { info, .. } = self.update_state.clone() {
            self.update_state = update::UpdateState::Available(info);
        }
        cx.notify();
    }

    pub(crate) fn install_app_update(&mut self, cx: &mut Context<Self>) {
        let update::UpdateState::Ready { info, path } = self.update_state.clone() else {
            return;
        };
        self.stop_audition(cx);
        self.lyric_calibration.stop();
        self.match_cancel.store(true, Ordering::Relaxed);
        for item in &self.downloads {
            item.cancel.store(true, Ordering::Relaxed);
        }
        match update::launch_install(&path, info.kind) {
            Ok(()) => {
                let _ = settings::save_settings(&self.settings);
                self.update_state = update::UpdateState::Installing(info);
                #[cfg(target_os = "windows")]
                {
                    self.tray = None;
                }
                cx.notify();
                // Match quiet.md: defer quit out of the click/entity update, and arm a short
                // watchdog so background threads (Tokio/audio/notify) can never stall exit and
                // leave the detached installer waiting forever.
                cx.defer(|cx| cx.quit());
                let _ = std::thread::Builder::new()
                    .name("update-exit-watchdog".into())
                    .spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        std::process::exit(0);
                    });
            }
            Err(err) => {
                self.update_state = update::UpdateState::Failed(format!("启动更新失败：{err:#}"));
                cx.notify();
            }
        }
    }
}

fn default_quality(song: &Song) -> String {
    let supported = plugins::bridge::supported_qualities(song);
    for preferred in ["lossless", "flac", "320k", "exhigh", "128k", "standard"] {
        if let Some(found) = supported.iter().find(|q| q.id.as_ref() == preferred) {
            return found.id.as_ref().to_owned();
        }
    }
    supported
        .first()
        .map(|q| q.id.as_ref().to_owned())
        .unwrap_or_else(|| "128k".into())
}

fn main() {
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--musicdesk-workbench-action-sample-probe") {
        let _ = workbench::action_sample_probe_main();
        return;
    }
    if std::env::args().any(|arg| arg == "--musicdesk-workbench-action-host") {
        let _ = workbench::action_worker_main();
        return;
    }
    if std::env::args().any(|arg| arg == "--musicdesk-plugin-host") {
        let _ = plugins::host_main();
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--musicdesk-source-probe") {
        smoke::source_probe();
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--musicdesk-lyric-inspect") {
        let path = std::env::args().nth(2).unwrap_or_default();
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).expect("lyric fixture"))
                .expect("lyric JSON");
        let entries = value.as_array().cloned().unwrap_or_else(|| vec![value]);
        for value in entries {
            let text = plugins::bridge::decode_lyrics(&value, &settings::AppSettings::default())
                .expect("decoded lyric");
            let d = lyrics::Document::parse(&text);
            println!(
                "{}",
                serde_json::json!({"lines":d.lines.len(), "words":d.lines.iter().map(|l| l.words.len()).sum::<usize>(),"timed":d.lines.iter().filter(|l|l.time_ms.is_some()).count()})
            );
        }
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--musicdesk-plugin-import") {
        let input = std::env::args().nth(2).unwrap_or_default();
        let runtime = tokio::runtime::Runtime::new().expect("test runtime");
        let result = runtime.block_on(plugins::import(input));
        println!(
            "{}",
            match result {
                Ok(plugins::PluginImport::Installed(n)) => serde_json::json!({"imported":n}),
                Ok(plugins::PluginImport::Review(review)) =>
                    serde_json::json!({"conflicts":review.conflicts}),
                Err(e) => serde_json::json!({"error":e.to_string()}),
            }
        );
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--musicdesk-plugin-update") {
        let runtime = tokio::runtime::Runtime::new().expect("test runtime");
        let result = runtime.block_on(async {
            if let Some(id) = std::env::args().nth(2) {
                plugins::update_selected(vec![id]).await
            } else {
                plugins::update_due(true).await
            }
        });
        println!(
            "{}",
            match result {
                Ok(n) => serde_json::json!({"updated":n}),
                Err(_) => serde_json::json!({"error":"update failed"}),
            }
        );
        return;
    }
    #[cfg(target_os = "windows")]
    if let Some(code) = file_actions::helper_entry() {
        std::process::exit(code);
    }
    let Some(_single_instance) = single_instance::acquire() else {
        return;
    };
    std::panic::set_hook(Box::new(|info| {
        let path = settings::settings_path().with_file_name("crash.log");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                file,
                "MusicDesk {}\n{info}\n{}\n",
                env!("CARGO_PKG_VERSION"),
                std::backtrace::Backtrace::force_capture()
            );
        }
    }));
    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            #[cfg(debug_assertions)]
            if std::env::args().nth(1).as_deref() == Some("--musicdesk-input-scroll-probe") {
                smoke::input_scroll_probe(cx);
                return;
            }
            gpui_component::Theme::global_mut(cx).colors.background = gpui::transparent_black();
            cx.on_action(|_: &layout::Quit, cx| cx.quit());
            #[cfg(target_os = "macos")]
            cx.set_menus(vec![gpui::Menu {
                name: "MusicDesk".into(),
                items: vec![gpui::MenuItem::action("退出 MusicDesk", layout::Quit)],
            }]);
            cx.bind_keys([
                gpui::KeyBinding::new("cmd-q", layout::Quit, None),
                gpui::KeyBinding::new("ctrl-\\", layout::ToggleSidebar, Some("MusicDesk")),
                gpui::KeyBinding::new("cmd-\\", layout::ToggleSidebar, Some("MusicDesk")),
                gpui::KeyBinding::new("ctrl-k", layout::ToggleCommandPalette, Some("MusicDesk")),
                gpui::KeyBinding::new("cmd-k", layout::ToggleCommandPalette, Some("MusicDesk")),
                gpui::KeyBinding::new("escape", layout::CloseSettings, Some("MusicDesk")),
                gpui::KeyBinding::new("ctrl-a", layout::SelectLibraryAll, Some("MusicDesk")),
                gpui::KeyBinding::new("cmd-a", layout::SelectLibraryAll, Some("MusicDesk")),
            ]);
            let runtime = Arc::new(
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("Tokio runtime should start"),
            );
            let initial_settings = {
                let _span = profile::span("startup", "load_settings");
                settings::load_settings()
            };
            #[cfg_attr(not(debug_assertions), allow(unused_mut))]
            let mut initial_size = size(
                px(initial_settings.window_width.unwrap_or(1180.)),
                px(initial_settings.window_height.unwrap_or(760.)),
            );
            #[cfg_attr(not(debug_assertions), allow(unused_mut))]
            let mut start_maximized = initial_settings.window_maximized;
            #[cfg(debug_assertions)]
            if let Some((w, h)) = std::env::var("MUSICDESK_TEST_WINDOW_SIZE")
                .ok()
                .and_then(|v| {
                    v.split_once('x')
                        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))
                })
                .filter(|(w, h)| *w >= 820. && *h >= 560. && *w <= 4096. && *h <= 2160.)
            {
                initial_size = size(px(w), px(h));
                start_maximized = false;
            }
            let bounds = Bounds::centered(None, initial_size, cx);
            let window_bounds = if start_maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            };
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    window_background: WindowBackgroundAppearance::Blurred,
                    window_min_size: Some(size(px(820.), px(560.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("MusicDesk".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(gpui::point(px(14.), px(17.))),
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let search_input = cx
                        .new(|cx| InputState::new(window, cx).placeholder("搜索歌曲、歌手或专辑"));
                    let title_input = ui::wrapped_input(window, cx, 1, 3, "标题");
                    let artist_input = ui::wrapped_input(window, cx, 1, 3, "歌手");
                    let album_input = ui::wrapped_input(window, cx, 1, 3, "专辑");
                    let library_index: Option<index::SharedIndex> = {
                        let _span = profile::span("startup", "open_library_index");
                        index::LibraryIndex::open_default()
                            .map(|index| Arc::new(std::sync::Mutex::new(index)))
                    };
                    let view = cx.new(|cx| {
                        let settings = initial_settings;
                        ui::set_animations_enabled(settings.animations_enabled);
                        let dark_mode = settings.appearance.is_dark(matches!(
                            window.appearance(),
                            WindowAppearance::Dark | WindowAppearance::VibrantDark
                        ));
                        let appearance_subscription = cx.observe_window_appearance(
                            window,
                            |this: &mut MusicDesk, window, cx| {
                                this.sync_appearance(window, cx);
                            },
                        );
                        MusicDesk {
                            #[cfg(target_os = "windows")]
                            tray: None,
                            overlays: overlays::OverlayStack::default(),
                            focus_handle: cx.focus_handle(),
                            search_input,
                            plugin_rename: ui::wrapped_input(
                                window,
                                cx,
                                1,
                                2,
                                "输入自定义插件名称",
                            ),
                            plugin_package_rename_input: ui::wrapped_input(
                                window,
                                cx,
                                1,
                                2,
                                "输入新的插件/包显示名称",
                            ),
                            plugin_editing_package: None,
                            plugin_config: ui::wrapped_input(window, cx, 4, 20, "{}"),
                            plugin_config_baseline: serde_json::Value::Null,
                            plugin_field_inputs: HashMap::new(),
                            plugin_secret_visible: Default::default(),
                            plugin_show_raw_json: false,
                            plugin_interval: cx
                                .new(|cx| InputState::new(window, cx).default_value("24")),
                            plugin_subscription: ui::wrapped_input(window, cx, 1, 3, "https://…"),
                            pref_download_concurrency_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .default_value(settings.download_concurrency.to_string())
                            }),
                            pref_download_connections_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .default_value(settings.download_connections.to_string())
                            }),
                            pref_filename_template_input: {
                                let entity =
                                    ui::wrapped_input(window, cx, 1, 3, "{title} - {artist}");
                                entity.update(cx, |s, cx| {
                                    s.set_value(
                                        settings.download_filename_template.clone(),
                                        window,
                                        cx,
                                    )
                                });
                                entity
                            },
                            pref_match_concurrency_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .default_value(settings.match_concurrency.to_string())
                            }),
                            pref_workbench_threads_input: cx.new(|cx| {
                                InputState::new(window, cx).default_value(
                                    settings.workbench_default_parallelism.to_string(),
                                )
                            }),
                            pref_download_show_advanced: false,
                            plugin_busy: false,
                            package_import_busy: false,
                            package_ui: packages::ui::PackageUiState::new(window, cx),
                            plugin_selected_group: None,
                            plugin_selected: None,
                            source_order_selected: HashMap::new(),
                            source_order_anchor: HashMap::new(),
                            source_context_menu: None,
                            ai_key_visible: false,
                            lrcshare_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("LrcShare API Key")
                                    .masked(true)
                            }),
                            title_input,
                            artist_input,
                            album_input,
                            lyrics_input: ui::wrapped_input(window, cx, 4, 20, "歌词"),
                            runtime,
                            api_key: settings::load_api_key(),
                            page: if plugins::has_music_search_plugin() {
                                Page::Search
                            } else {
                                Page::Library
                            },
                            results: Vec::new(),

                            quality_by_song: HashMap::new(),
                            library_paths: Vec::new(),
                            library_cache: HashMap::new(),
                            library_cache_order: Default::default(),
                            library_fallback: Vec::new(),
                            library_loading: Default::default(),
                            library_view_generation: 0,
                            library_view_signature: None,
                            library_health_filter: library_health::HealthFilter::All,
                            library_duplicate_paths: Default::default(),
                            library_duplicate_groups: Vec::new(),
                            lossless_check_result: None,
                            command_palette_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("搜索页面、工作台流程或本地曲目… (Enter 执行)")
                            }),
                            workbench_state: workbench::load_state(),
                            workbench_triggers: workbench::triggers::TriggerStore::load(),
                            workbench_draft: None,
                            workbench_page: Default::default(),
                            workbench_chat_open: false,
                            workbench_flow_show_inputs: false,
                            workbench_action_filter: cx
                                .new(|cx| InputState::new(window, cx).placeholder("搜索动作")),
                            workbench_ai: workbench::assistant::AssistantState::new(window, cx),
                            workbench_selected: None,
                            workbench_selected_step: None,
                            workbench_selected_assets: Default::default(),
                            workbench_selection_anchor: None,
                            workbench_asset_sort: workbench::WorkbenchAssetSort::Path,
                            workbench_asset_sort_descending: false,
                            workbench_asset_metadata: HashMap::new(),
                            workbench_metadata_loading: false,
                            workbench_metadata_refresh_pending: false,
                            workbench_collapsed_groups: Default::default(),
                            library_folder_collapsed: Default::default(),
                            workbench_pending_action_import: None,
                            workbench_pending_flow_import: None,
                            workbench_run_dialog: None,
                            workbench_action_selected_id: None,
                            workbench_action_tab: None,
                            workbench_action_target: workbench::ActionTarget::AudioFile,
                            workbench_action_kind: workbench::ImplementationKind::Rename,
                            workbench_action_capabilities: vec!["rename".into()],
                            workbench_action_name_input: ui::wrapped_input(
                                window,
                                cx,
                                1,
                                2,
                                "动作名称",
                            ),
                            workbench_action_template_input: ui::wrapped_input(
                                window,
                                cx,
                                1,
                                3,
                                "例如 {artist} - {title}.{ext}",
                            ),
                            workbench_action_script_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("function run(ctx, item, input) { ... }")
                            }),
                            workbench_action_input_rows: Vec::new(),
                            workbench_flow_input_rows: Vec::new(),
                            workbench_name_input: ui::wrapped_input(window, cx, 1, 2, "流程名称"),
                            workbench_parallelism_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("并行度")),
                            workbench_parameter_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("步骤参数 JSON")),
                            workbench_parameter_inputs: HashMap::new(),
                            workbench_action_manifest_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("动作定义 JSON")),
                            workbench_action_test_result: String::new(),
                            workbench_busy: false,
                            workbench_running_actions: Default::default(),
                            workbench_ui: workbench::WorkbenchUiState::new(window, cx),
                            selected_library_path: None,
                            library_fields: [false; 22],
                            extra_tag_inputs: [
                                "专辑歌手",
                                "流派",
                                "年份",
                                "音轨序号",
                                "作曲",
                                "作词",
                                "备注",
                                "版权",
                                "发行方",
                                "语言",
                                "碟号",
                                "总碟数",
                                "总曲数",
                                "BPM",
                                "指挥",
                                "ISRC",
                                "发行日期",
                            ]
                            .map(|name| ui::wrapped_input(window, cx, 1, 3, name)),
                            downloads: Vec::new(),
                            download_manager: {
                                let manager =
                                    download::DownloadManager::new(settings.download_concurrency)
                                        .expect("download client");
                                manager.configure(
                                    settings.download_concurrency,
                                    settings.download_connections,
                                );
                                manager.set_naming(
                                    settings.download_filename_template.clone(),
                                    settings.download_folder_mode,
                                );
                                Arc::new(manager)
                            },
                            selected_search: None,
                            scrollers: Default::default(),
                            previews: HashMap::new(),
                            search_busy: false,
                            search_scope: task::TaskScope::default(),
                            search_source_filter: source_filter::SourceFilter::default(),
                            match_source_filter: source_filter::SourceFilter::default(),
                            search_source_menu_open: false,
                            match_source_menu_open: false,
                            search_query: String::new(),
                            selection_anchor: None,
                            cover_zoom: 1.,
                            cover_scroll: gpui::ScrollHandle::new(),
                            thumbnail_cache: Default::default(),
                            thumbnail_dimensions: Default::default(),
                            thumbnail_loading: Default::default(),
                            selected_paths: Default::default(),
                            library_filter: cx.new(|cx| {
                                InputState::new(window, cx).placeholder("筛选标题、歌手或文件名")
                            }),
                            library_busy: false,
                            folder_dialog_open: false,
                            directory_watch: Default::default(),
                            library_scanner: Arc::new(std::sync::Mutex::new(
                                watcher::Scanner::new(library_index.clone()),
                            )),
                            library_index: library_index.clone(),
                            matching_busy: false,
                            match_done: 0,
                            match_total: 0,
                            match_success: 0,
                            match_report: None,
                            candidate_searching: false,
                            candidate_scope: task::TaskScope::default(),
                            match_cancel: Arc::new(AtomicBool::new(false)),
                            match_candidates: Vec::new(),
                            match_candidates_all: Vec::new(),
                            candidate_path: None,
                            match_query: cx.new(|cx| {
                                InputState::new(window, cx).placeholder("歌名 歌手，修改后重新查找")
                            }),
                            editor_open: false,
                            editor_matching: false,
                            match_scope: workspace::MatchScope::Configured,
                            chosen_candidate: None,
                            field_sources: std::array::from_fn(|_| None),
                            draft_matched_values: std::array::from_fn(|_| None),
                            draft_force_fields: [false; 22],
                            draft_cover: None,
                            draft_original_cover: None,
                            draft_cover_dimensions: None,
                            draft_cover_image: None,
                            library_batch: false,
                            library_collapsed_folders: Default::default(),
                            library_menu: None,
                            library_drag_origin: None,
                            library_drag_active: false,
                            workspace_width: 800.,
                            workspace_height: 712.,
                            sidebar_drag: false,
                            sidebar_actual_width: 240.,
                            compact_layout: false,
                            show_candidates: true,
                            lyric_structure_inputs: std::array::from_fn(|i| {
                                ui::wrapped_input(window, cx, 1, 2, ttml_editor::LABELS[i])
                            }),
                            lyric_structure_node: 0,
                            lyric_calibration: Default::default(),
                            calibration_cancel: Arc::new(AtomicBool::new(false)),
                            calibration_generation: 0,
                            lyric_mode: lyrics::Mode::Preview,
                            lyric_editor_open: false,
                            _input_subscriptions: Vec::new(),
                            lyric_document: Default::default(),
                            lyric_line_id: None,
                            lyric_word_line: None,
                            lyric_line: 0,
                            lyric_text: ui::wrapped_input(window, cx, 1, 3, "当前句歌词"),
                            lyric_time: ui::wrapped_input(window, cx, 1, 2, "00:00.000"),
                            lyric_end: ui::wrapped_input(window, cx, 1, 2, "句末时间"),
                            lyric_translation: ui::wrapped_input(window, cx, 1, 3, "翻译"),
                            lyric_romanization: ui::wrapped_input(
                                window,
                                cx,
                                1,
                                3,
                                "音译 / 罗马音",
                            ),
                            lyric_voice: ui::wrapped_input(window, cx, 1, 2, "声部，例如 v1 / v2"),
                            lyric_word_start: ui::wrapped_input(window, cx, 1, 2, "词首时间"),
                            lyric_word_end: ui::wrapped_input(window, cx, 1, 2, "词末时间"),
                            lyric_word_text: ui::wrapped_input(window, cx, 1, 2, "当前词"),
                            lyric_offset: {
                                let state = ui::wrapped_input(window, cx, 1, 2, "毫秒");
                                state.update(cx, |state, cx| state.set_value("100", window, cx));
                                state
                            },
                            lyric_word: 0,
                            lyric_selection: Default::default(),
                            lyric_output: lyrics::Output::Ttml,
                            lyric_speed: 1.,
                            lyric_latency: settings.lyric_input_latency_ms,
                            lyric_word_capture: false,
                            lyric_converting: false,
                            lyric_capture_last: None,
                            lyric_timing_started: None,
                            lyric_output_intent: None,
                            lyric_analysis: None,
                            lyric_timeline: Default::default(),
                            lyric_analysis_busy: false,
                            lyric_analysis_cancel: Arc::new(AtomicBool::new(false)),
                            lyric_audio_duration: 0,
                            lyric_converted: false,
                            lyric_journal: edit_journal::Journal::default(),
                            lyric_last_followed_line: None,
                            audition: {
                                let mut player = audition::AuditionPlayer::new();
                                player.set_output_device(settings.audio_output_device.clone());
                                player
                            },
                            audition_cancel: Arc::new(AtomicBool::new(false)),
                            audition_generation: 0,
                            audition_ticker_id: 0,
                            audition_error: None,
                            audition_queue: Vec::new(),
                            audition_queue_index: None,
                            audition_loop: audition::AuditionLoopMode::default(),
                            audition_scrub_dragging: false,
                            audition_scrub_ratio: None,
                            audition_volume_dragging: false,
                            audition_volume_menu_open: false,
                            audition_volume_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
                            audition_play_started: std::time::Instant::now(),
                            audition_lyrics_slot_width: std::rc::Rc::new(std::cell::Cell::new(0.)),
                            audition_lyrics: Default::default(),
                            audition_display_lines: Vec::new(),
                            audition_lyrics_loading: false,
                            audition_lyric_line_idx: None,
                            audition_lyric_seq: 0,
                            audio_output_devices: Vec::new(),
                            audio_devices_loading: false,
                            hide_unplayable_search: true,
                            unplayable_songs: Default::default(),
                            dismissed_plugin_warnings: Default::default(),
                            update_state: update::UpdateState::default(),
                            update_cancel: Arc::new(AtomicBool::new(false)),
                            update_announced_version: None,
                            update_ready_toast_dismissed: None,
                            watch_attempts: HashMap::new(),
                            watch_report: String::new(),
                            background_mode: false,
                            toast: None,
                            toast_error: false,
                            toast_started: std::time::Instant::now(),
                            toast_generation: 0,
                            settings_status: String::new(),
                            status: String::new(),
                            settings,
                            dark_mode,
                            settings_page: preferences::SettingsPage::General,
                            page_before_settings: if plugins::has_music_search_plugin() {
                                Page::Search
                            } else {
                                Page::Library
                            },
                            show_licenses: false,
                            changelog_expanded: std::iter::once(
                                env!("CARGO_PKG_VERSION").to_string(),
                            )
                            .collect(),
                            anim: Default::default(),
                            _appearance_subscription: appearance_subscription,
                        }
                    });
                    view.update(cx, |this, cx| {
                        this.sync_appearance(window, cx);
                        let query_subscription =
                            cx.subscribe(&this.search_input, |this, _, event, cx| {
                                if matches!(
                                    event,
                                    gpui_component::input::InputEvent::PressEnter { .. }
                                ) && !this.search_busy
                                {
                                    this.search(cx);
                                }
                            });
                        let filter_subscription = cx.subscribe(
                            &this.library_filter,
                            |this, _, event: &gpui_component::input::InputEvent, cx| {
                                if matches!(event, gpui_component::input::InputEvent::Change) {
                                    this.refresh_library_view(cx);
                                }
                                cx.notify();
                            },
                        );
                        let palette_subscription = cx.subscribe(
                            &this.command_palette_input,
                            |_, _, _: &gpui_component::input::InputEvent, cx| {
                                cx.notify();
                            },
                        );
                        this._input_subscriptions = vec![
                            query_subscription,
                            filter_subscription,
                            palette_subscription,
                        ];
                        this.restore_download_queue(cx);
                        this._input_subscriptions.push(cx.subscribe_in(
                            &this.pref_filename_template_input,
                            window,
                            |this, entity, event, window, cx| match event {
                                gpui_component::input::InputEvent::PressEnter { .. } => {
                                    this.save_download_filename_template(cx);
                                }
                                gpui_component::input::InputEvent::Change => {
                                    if ui::normalize_wrapped_single_line(entity, window, cx) {
                                        this.save_download_filename_template(cx);
                                    }
                                    cx.notify();
                                }
                                _ => {}
                            },
                        ));
                        let input = this.workbench_parallelism_input.clone();
                        this._input_subscriptions.push(cx.subscribe_in(
                            &input,
                            window,
                            |_, _entity, event: &gpui_component::input::InputEvent, _window, cx| {
                                if matches!(event, gpui_component::input::InputEvent::Change) {
                                    cx.notify();
                                }
                            },
                        ));
                        for input in [
                            this.title_input.clone(),
                            this.artist_input.clone(),
                            this.album_input.clone(),
                            this.lyric_text.clone(),
                            this.lyric_time.clone(),
                            this.lyric_end.clone(),
                            this.lyric_word_start.clone(),
                            this.lyric_word_end.clone(),
                            this.lyric_word_text.clone(),
                            this.lyric_translation.clone(),
                            this.lyric_romanization.clone(),
                            this.lyric_voice.clone(),
                            this.workbench_name_input.clone(),
                            this.plugin_package_rename_input.clone(),
                            this.plugin_rename.clone(),
                            this.plugin_subscription.clone(),
                        ]
                        .into_iter()
                        .chain(this.extra_tag_inputs.clone())
                        {
                            this._input_subscriptions.push(cx.subscribe_in(
                                &input,
                                window,
                                |_, _, event: &gpui_component::input::InputEvent, _, cx| {
                                    if matches!(event, gpui_component::input::InputEvent::Change) {
                                        cx.notify();
                                    }
                                },
                            ));
                        }
                        this._input_subscriptions.push(cx.subscribe(
                            &this.lyrics_input,
                            |this, input, event, cx| {
                                if matches!(event, gpui_component::input::InputEvent::Change)
                                    && this.page == Page::Library
                                    && this.lyric_editor_open
                                    && this.lyric_mode == lyrics::Mode::Raw
                                {
                                    let source = input.read(cx).value();
                                    let trimmed = source.trim_start();
                                    if !trimmed.starts_with('<')
                                        || roxmltree::Document::parse(trimmed).is_ok()
                                    {
                                        let mut document = lyrics::Document::parse(&source);
                                        document.carry_ids_from(&this.lyric_document);
                                        this.lyric_document = document;
                                        this.sync_audition_lyric_document();
                                    }
                                }
                                cx.notify();
                            },
                        ));
                        this._input_subscriptions.push(cx.subscribe(
                            &this.match_query,
                            |this, _, event, cx| {
                                if matches!(
                                    event,
                                    gpui_component::input::InputEvent::PressEnter { .. }
                                ) {
                                    this.find_candidates(cx);
                                }
                            },
                        ));
                        this.focus_handle.focus(window, cx);
                        #[cfg(debug_assertions)]
                        this.seed_ui_fixture(window, cx);
                    });
                    #[cfg(target_os = "windows")]
                    {
                        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw())
                        {
                            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as usize,
                            _ => 0,
                        };
                        if hwnd != 0 {
                            match tray::Tray::new() {
                                Ok((tray, mut events)) => {
                                    view.update(cx, |this, _| this.tray = Some(tray));
                                    let weak = view.downgrade();
                                    cx.spawn(async move |cx| {
                                        while let Some(event) = events.recv().await {
                                            if weak
                                                .update(cx, |this, cx| match event {
                                                    tray::Event::Show => {
                                                        this.background_mode = false;
                                                        tray::set_visible(hwnd, true);
                                                        cx.notify();
                                                    }
                                                    tray::Event::Quit => {
                                                        let _ =
                                                            settings::save_settings(&this.settings);
                                                        this.cancel_lyric_calibration();
                                                        this.audition.stop();
                                                        this.match_cancel
                                                            .store(true, Ordering::Relaxed);
                                                        for item in &this.downloads {
                                                            item.cancel
                                                                .store(true, Ordering::Relaxed);
                                                        }
                                                        this.tray = None;
                                                        cx.quit();
                                                    }
                                                })
                                                .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    })
                                    .detach();
                                }
                                Err(error) => view.update(cx, |this, _| {
                                    this.status = format!("托盘初始化失败：{error}")
                                }),
                            }
                            let weak = view.downgrade();
                            window.on_window_should_close(cx, move |_, cx| {
                                let hidden = weak
                                    .update(cx, |this, _| {
                                        if this.settings.close_to_tray && this.tray.is_some() {
                                            let _ = settings::save_settings(&this.settings);
                                            this.background_mode = true;
                                            this.audition.pause();
                                            this.cancel_lyric_calibration();
                                            tray::set_visible(hwnd, false);
                                            true
                                        } else {
                                            let _ = settings::save_settings(&this.settings);
                                            this.cancel_lyric_calibration();
                                            this.audition.stop();
                                            this.match_cancel.store(true, Ordering::Relaxed);
                                            for item in &this.downloads {
                                                item.cancel.store(true, Ordering::Relaxed);
                                            }
                                            this.tray = None;
                                            false
                                        }
                                    })
                                    .unwrap_or(false);
                                if !hidden {
                                    cx.quit();
                                }
                                !hidden
                            });
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let weak = view.downgrade();
                        window.on_window_should_close(cx, move |_, cx| {
                            let _ = weak.update(cx, |this, _| {
                                let _ = settings::save_settings(&this.settings);
                                this.cancel_lyric_calibration();
                                this.audition.stop();
                                this.match_cancel.store(true, Ordering::Relaxed);
                                for item in &this.downloads {
                                    item.cancel.store(true, Ordering::Relaxed);
                                }
                            });
                            cx.quit();
                            true
                        });
                    }
                    #[cfg(debug_assertions)]
                    if std::env::var_os("MUSICDESK_TEST_PICKER").is_some() {
                        let handle = window.window_handle();
                        let view = view.clone();
                        cx.spawn(async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(2))
                                .await;
                            let _ = handle.update(cx, |_, window, cx| {
                                view.update(cx, |this, cx| this.import_library(window, cx))
                            });
                        })
                        .detach();
                    }
                    view.update(cx, |this, cx| {
                        this.refresh_audio_output_devices(cx);
                        this.start_library_watch(cx);
                        this.start_workbench_automation(cx);
                        this.start_update_scheduler(cx);
                        this.start_package_sync_scheduler(cx);
                    });
                    cx.new(|cx| gpui_component::Root::new(view, window, cx))
                },
            );
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    eprintln!("打开 MusicDesk 窗口失败 · {error:#}");
                    cx.update(|cx| cx.quit());
                    std::process::exit(1);
                }
            })
            .detach();
        });
}
