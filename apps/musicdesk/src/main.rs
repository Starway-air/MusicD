#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod actions;
mod audio_analysis;
mod calibration;
mod domain;
mod download;
mod edit_journal;
mod extra_sources;
mod file_actions;
mod folder_dialog;
mod index;
mod layout;
mod library;
mod library_workspace;
mod lyric_advanced;
mod lyric_timeline;
mod lyric_workspace;
mod lyrics;
mod matching;
mod overlays;
mod plugins;
mod preferences;
mod provider;
mod qrc;
mod search_order;
mod selection;
mod settings;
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
mod watcher;
mod workbench;
mod workbench_actions;
mod workspace;

use domain::Song;
use gpui::{
    App, Application, Bounds, Context, Entity, Subscription, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, prelude::*, px, rgb, rgba, size,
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

static DARK_MODE: AtomicBool = AtomicBool::new(false);

fn theme_color(light: u32, dark: u32) -> gpui::Rgba {
    rgb(if DARK_MODE.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

fn theme_rgba(light: u32, dark: u32) -> gpui::Rgba {
    rgba(if DARK_MODE.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Queue,
    Library,
    Workbench,
    Settings,
}

struct MusicDesk {
    #[cfg(target_os = "windows")]
    tray: Option<tray::Tray>,
    focus_handle: gpui::FocusHandle,
    search_input: Entity<InputState>,
    key_input: Entity<InputState>,
    plugin_input: Entity<InputState>,
    plugin_config: Entity<InputState>,
    plugin_interval: Entity<InputState>,
    plugin_subscription: Entity<InputState>,
    plugin_busy: bool,
    plugin_downgrade_pending: Vec<String>,
    plugin_downgrade_message: String,
    plugin_selected_group: Option<String>,
    plugin_selected: Option<String>,
    lrcshare_input: Entity<InputState>,
    title_input: Entity<InputState>,
    artist_input: Entity<InputState>,
    album_input: Entity<InputState>,
    lyrics_input: Entity<InputState>,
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
    workbench_state: workbench::WorkbenchState,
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

    workbench_pending_action_import: Option<workbench::CustomAction>,
    workbench_pending_flow_import: Option<workbench::WorkflowBundle>,
    workbench_run_dialog: Option<workbench::RunDialog>,
    workbench_action_selected_id: Option<String>,
    workbench_action_target: workbench::ActionTarget,
    workbench_action_kind: workbench::ImplementationKind,
    workbench_action_name_input: Entity<InputState>,
    workbench_action_template_input: Entity<InputState>,
    workbench_action_script_input: Entity<InputState>,
    workbench_action_input_rows: Vec<workbench::ActionInputEditor>,
    workbench_flow_input_rows: Vec<workbench::ActionInputEditor>,
    workbench_name_input: Entity<InputState>,
    workbench_parallelism_input: Entity<InputState>,
    workbench_parameter_input: Entity<InputState>,
    workbench_parameter_inputs: HashMap<String, Entity<InputState>>,
    workbench_action_manifest_input: Entity<InputState>,
    workbench_action_test_result: String,
    workbench_preview: Vec<workbench::PreviewRow>,
    workbench_busy: bool,
    workbench_running_actions: HashMap<
        String,
        (
            std::collections::HashSet<String>,
            std::collections::HashSet<String>,
        ),
    >,
    workbench_pending_run: Option<(workbench::Workflow, Vec<std::path::PathBuf>)>,
    selected_library_path: Option<std::path::PathBuf>,
    library_fields: [bool; 22],
    extra_tag_inputs: [Entity<InputState>; 17],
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
    thumbnail_cache: HashMap<String, Option<Arc<gpui::Image>>>,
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
    workspace_width: f32,
    workspace_height: f32,
    sidebar_drag: bool,
    sidebar_actual_width: f32,
    show_candidates: bool,
    lyric_mode: lyrics::Mode,
    lyric_structure_inputs: [Entity<InputState>; 9],
    lyric_structure_node: usize,
    lyric_calibration: calibration::Session,
    lyric_editor_open: bool,
    _input_subscriptions: Vec<Subscription>,
    lyric_document: lyrics::Document,
    lyric_line_id: Option<lyrics::LineId>,
    lyric_word_line: Option<lyrics::LineId>,
    lyric_line: usize,
    lyric_text: Entity<InputState>,
    lyric_time: Entity<InputState>,
    lyric_end: Entity<InputState>,
    lyric_translation: Entity<InputState>,
    lyric_romanization: Entity<InputState>,
    lyric_voice: Entity<InputState>,
    lyric_word_start: Entity<InputState>,
    lyric_word_end: Entity<InputState>,
    lyric_word_text: Entity<InputState>,
    lyric_offset: Entity<InputState>,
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
    playback: Option<lyrics::Playback>,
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
    _appearance_subscription: Subscription,
}

impl MusicDesk {
    fn search(&mut self, cx: &mut Context<Self>) {
        let keyword = self.search_input.read(cx).value().to_string();
        let key = self.api_key.clone().unwrap_or_default();
        if key.is_empty() && !plugins::download_available() {
            self.status = "请在设置中导入下载来源或填写 API Key".into();
            cx.notify();
            return;
        }
        if keyword.trim().is_empty() {
            self.status = "请输入歌名或歌手".into();
            cx.notify();
            return;
        }
        if !self.settings.download_sources.any_enabled() {
            self.status = "请至少启用一个搜索来源".into();
            cx.notify();
            return;
        }
        self.previews.clear();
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
    fn select_library_track(
        &mut self,
        track: library::LibraryTrack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.playback = None;
        self.lyric_editor_open = false;
        self.match_candidates.clear();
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
        self.lyric_calibration.stop();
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
    fn source_enabled(&self, platform: &str) -> bool {
        match sources::download_index(platform) {
            Some(index) => self.settings.download_sources.enabled(index),
            None => true,
        }
    }
}

fn default_quality(song: &Song) -> &'static str {
    if song.provider_id == "lx" {
        return domain::LX_QUALITIES
            .iter()
            .find(|q| plugins::bridge::quality_supported(song, q.id))
            .map(|q| q.id)
            .unwrap_or("128k");
    }
    if song.platform == "netease" {
        "lossless"
    } else {
        "flac"
    }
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
                Ok(n) => serde_json::json!({"imported":n}),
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
    Application::new()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            gpui_component::Theme::global_mut(cx).colors.background = gpui::transparent_black();
            cx.bind_keys([
                gpui::KeyBinding::new("ctrl-\\", layout::ToggleSidebar, Some("MusicDesk")),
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
            runtime.spawn(async {
                loop {
                    let _ = plugins::update_due(false).await;
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            });
            let initial_size = size(px(1180.), px(760.));
            #[cfg(debug_assertions)]
            let initial_size = std::env::var("MUSICDESK_TEST_WINDOW_SIZE")
                .ok()
                .and_then(|v| {
                    v.split_once('x')
                        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)))
                })
                .filter(|(w, h)| *w >= 820. && *h >= 560. && *w <= 4096. && *h <= 2160.)
                .map(|(w, h)| size(px(w), px(h)))
                .unwrap_or(initial_size);
            let bounds = Bounds::centered(None, initial_size, cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_background: WindowBackgroundAppearance::Blurred,
                    window_min_size: Some(size(px(820.), px(560.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("MusicDesk".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let search_input = cx
                        .new(|cx| InputState::new(window, cx).placeholder("搜索歌曲、歌手或专辑"));
                    let key_input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("chksz_…")
                            .masked(true)
                    });
                    let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("标题"));
                    let artist_input = cx.new(|cx| InputState::new(window, cx).placeholder("歌手"));
                    let album_input = cx.new(|cx| InputState::new(window, cx).placeholder("专辑"));
                    let lyrics_input =
                        cx.new(|cx| InputState::new(window, cx).multi_line().placeholder("歌词"));
                    let library_index: Option<index::SharedIndex> =
                        index::LibraryIndex::open_default()
                            .map(|index| Arc::new(std::sync::Mutex::new(index)));
                    let view = cx.new(|cx| {
                        let settings = settings::load_settings();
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
                            key_input,
                            plugin_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .multi_line()
                                    .placeholder("订阅地址（每行一个） / LX 脚本")
                            }),
                            plugin_config: cx.new(|cx| {
                                InputState::new(window, cx).multi_line().placeholder("{}")
                            }),
                            plugin_interval: cx
                                .new(|cx| InputState::new(window, cx).default_value("24")),
                            plugin_subscription: cx
                                .new(|cx| InputState::new(window, cx).placeholder("https://…")),
                            plugin_busy: false,
                            plugin_downgrade_pending: Vec::new(),
                            plugin_downgrade_message: String::new(),
                            plugin_selected_group: None,
                            plugin_selected: None,
                            lrcshare_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("LrcShare API Key")
                                    .masked(true)
                            }),
                            title_input,
                            artist_input,
                            album_input,
                            lyrics_input,
                            runtime,
                            api_key: settings::load_api_key(),
                            page: Page::Search,
                            results: Vec::new(),

                            quality_by_song: HashMap::new(),
                            library_paths: Vec::new(),
                            library_cache: HashMap::new(),
                            library_cache_order: Default::default(),
                            library_fallback: Vec::new(),
                            library_loading: Default::default(),
                            library_view_generation: 0,
                            library_view_signature: None,
                            workbench_state: workbench::load_state(),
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
                            workbench_action_target: workbench::ActionTarget::AudioFile,
                            workbench_action_kind: workbench::ImplementationKind::Rename,
                            workbench_action_name_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("动作名称")),
                            workbench_action_template_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("例如 {artist} - {title}.{ext}")
                            }),
                            workbench_action_script_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .code_editor("javascript")
                                    .placeholder("function run(ctx, item, input) { ... }")
                            }),
                            workbench_action_input_rows: Vec::new(),
                            workbench_flow_input_rows: Vec::new(),
                            workbench_name_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("流程名称")),
                            workbench_parallelism_input: cx
                                .new(|cx| InputState::new(window, cx).placeholder("并行度")),
                            workbench_parameter_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .code_editor("json")
                                    .placeholder("步骤参数 JSON")
                            }),
                            workbench_parameter_inputs: HashMap::new(),
                            workbench_action_manifest_input: cx.new(|cx| {
                                InputState::new(window, cx)
                                    .code_editor("json")
                                    .placeholder("动作定义 JSON")
                            }),
                            workbench_action_test_result: String::new(),
                            workbench_preview: Vec::new(),
                            workbench_busy: false,
                            workbench_running_actions: Default::default(),
                            workbench_pending_run: None,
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
                            .map(|name| cx.new(|cx| InputState::new(window, cx).placeholder(name))),
                            downloads: Vec::new(),
                            download_manager: Arc::new(
                                download::DownloadManager::new(3).expect("download client"),
                            ),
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
                            library_scanner: {
                                let shared = index::LibraryIndex::open_default()
                                    .map(|index| Arc::new(std::sync::Mutex::new(index)));
                                Arc::new(std::sync::Mutex::new(watcher::Scanner::new(
                                    shared.clone(),
                                )))
                            },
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
                            workspace_width: 800.,
                            workspace_height: 712.,
                            sidebar_drag: false,
                            sidebar_actual_width: 240.,
                            compact_layout: false,
                            show_candidates: true,
                            lyric_structure_inputs: std::array::from_fn(|i| {
                                cx.new(|cx| {
                                    InputState::new(window, cx).placeholder(ttml_editor::LABELS[i])
                                })
                            }),
                            lyric_structure_node: 0,
                            lyric_calibration: Default::default(),
                            lyric_mode: lyrics::Mode::Preview,
                            lyric_editor_open: false,
                            _input_subscriptions: Vec::new(),
                            lyric_document: Default::default(),
                            lyric_line_id: None,
                            lyric_word_line: None,
                            lyric_line: 0,
                            lyric_text: cx
                                .new(|cx| InputState::new(window, cx).placeholder("当前句歌词")),
                            lyric_time: cx
                                .new(|cx| InputState::new(window, cx).placeholder("00:00.000")),
                            lyric_end: cx
                                .new(|cx| InputState::new(window, cx).placeholder("句末时间")),
                            lyric_translation: cx
                                .new(|cx| InputState::new(window, cx).placeholder("翻译")),
                            lyric_romanization: cx
                                .new(|cx| InputState::new(window, cx).placeholder("音译 / 罗马音")),
                            lyric_voice: cx.new(|cx| {
                                InputState::new(window, cx).placeholder("声部，例如 v1 / v2")
                            }),
                            lyric_word_start: cx
                                .new(|cx| InputState::new(window, cx).placeholder("词首时间")),
                            lyric_word_end: cx
                                .new(|cx| InputState::new(window, cx).placeholder("词末时间")),
                            lyric_word_text: cx
                                .new(|cx| InputState::new(window, cx).placeholder("当前词")),
                            lyric_offset: cx.new(|cx| {
                                let mut state = InputState::new(window, cx).placeholder("毫秒");
                                state.set_value("100", window, cx);
                                state
                            }),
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
                            playback: None,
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
                            page_before_settings: Page::Search,
                            show_licenses: false,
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
                        this._input_subscriptions = vec![query_subscription, filter_subscription];
                        for input in [
                            this.title_input.clone(),
                            this.artist_input.clone(),
                            this.album_input.clone(),
                            this.lyrics_input.clone(),
                            this.lyric_text.clone(),
                            this.lyric_time.clone(),
                            this.lyric_end.clone(),
                            this.lyric_word_start.clone(),
                            this.lyric_word_end.clone(),
                            this.lyric_word_text.clone(),
                            this.lyric_translation.clone(),
                            this.lyric_romanization.clone(),
                            this.lyric_voice.clone(),
                        ]
                        .into_iter()
                        .chain(this.extra_tag_inputs.clone())
                        {
                            this._input_subscriptions.push(cx.subscribe(
                                &input,
                                |_, _, _: &gpui_component::input::InputEvent, cx| cx.notify(),
                            ));
                        }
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
                        this.focus_handle.focus(window);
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
                                            this.background_mode = true;
                                            if let Some(playback) = &this.playback {
                                                playback.sink.pause();
                                            }
                                            tray::set_visible(hwnd, false);
                                            true
                                        } else {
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
                    view.update(cx, |this, cx| this.start_library_watch(cx));
                    cx.new(|cx| gpui_component::Root::new(view.into(), window, cx))
                },
            )
            .expect("MusicDesk window should open");
        });
}
