use crate::backdrop::{BackdropMaterial, GlassScope};
use crate::sources::{DownloadSources, SourceSet};
use anyhow::Result;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

const CREDENTIAL_SERVICE: &str = "MusicDesk";
const CREDENTIAL_ACCOUNT: &str = "chksz";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    QuietFrost,
    FluentAcrylic,
    MacSonoma,
    LinearObsidian,
    RaycastEmber,
    NordicAurora,
    Catppuccin,
    TokyoNight,
    SolarizedPaper,
    RosePine,
    MonochromeInk,
    EmeraldGlass,
}

impl ThemePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::QuietFrost => "Quiet Frost",
            Self::FluentAcrylic => "Fluent Acrylic",
            Self::MacSonoma => "Mac Sonoma",
            Self::LinearObsidian => "Linear Obsidian",
            Self::RaycastEmber => "Raycast Ember",
            Self::NordicAurora => "Nordic Aurora",
            Self::Catppuccin => "Catppuccin",
            Self::TokyoNight => "Tokyo Night",
            Self::SolarizedPaper => "Solarized Paper",
            Self::RosePine => "Rose Pine",
            Self::MonochromeInk => "Monochrome Ink",
            Self::EmeraldGlass => "Emerald Glass",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    #[default]
    Source,
    Relevance,
    Title,
    Artist,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySort {
    #[default]
    Filename,
    Title,
    Artist,
    Album,
    Duration,
    ModifiedTime,
    Format,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LibraryFolder {
    pub path: PathBuf,
    pub auto_scan: bool,
    pub auto_match: bool,
}
impl Default for LibraryFolder {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            auto_scan: true,
            auto_match: false,
        }
    }
}
impl LibrarySort {
    pub const ALL: [(Self, &'static str); 7] = [
        (Self::Filename, "文件名"),
        (Self::Title, "歌名"),
        (Self::Artist, "歌手"),
        (Self::Album, "专辑"),
        (Self::Duration, "时长"),
        (Self::ModifiedTime, "修改时间"),
        (Self::Format, "文件类型"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadFolderMode {
    #[default]
    Flat,
    ByArtist,
    ByArtistAlbum,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub ai_models: Vec<crate::workbench::assistant::ModelProfile>,
    pub ai_default_model: Option<String>,
    #[serde(skip)]
    pub plugin_match_capability: Option<String>,
    pub close_to_tray: bool,
    pub auto_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_market_url: Option<String>,
    pub download_concurrency: usize,
    pub match_concurrency: usize,
    pub download_connections: usize,
    pub workbench_default_parallelism: usize,
    pub download_directory: PathBuf,
    pub download_filename_template: String,
    pub download_folder_mode: DownloadFolderMode,
    pub auto_tag_downloads: bool,
    pub auto_tag_new_files: bool,
    pub lyric_sources: SourceSet<11>,
    pub tag_sources: SourceSet<11>,
    pub lyric_follow_playback: bool,
    pub lyric_prefer_word: bool,
    pub lyric_input_latency_ms: i64,
    pub lyric_translation: bool,
    pub lyric_romanization: bool,
    pub lyric_auto_simplify: bool,
    pub lyric_strip_credits: bool,
    #[serde(deserialize_with = "deserialize_fields")]
    pub match_fields: [bool; 22],
    pub overwrite_existing_tags: bool,
    pub library_directory: Option<PathBuf>,
    pub library_folders: Vec<LibraryFolder>,
    pub library_group_by_folder: bool,
    pub embed_lyrics: bool,
    pub save_sidecar_lrc: bool,
    pub appearance: Appearance,
    #[serde(default)]
    pub theme_preset: ThemePreset,
    #[serde(default)]
    pub glass_scope: GlassScope,
    #[serde(default = "default_sidebar_opacity")]
    pub sidebar_opacity: u8,
    #[serde(default = "default_canvas_opacity")]
    pub canvas_opacity: u8,
    // Kept for settings written by versions before the scope selector.
    pub(crate) glass_sidebar: bool,
    #[serde(default)]
    pub(crate) backdrop_material: BackdropMaterial,
    pub animations_enabled: bool,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub window_maximized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_height: Option<f32>,
    pub library_grid: bool,
    pub library_double_click_matches: bool,
    pub library_sort: LibrarySort,
    pub library_sort_descending: bool,
    pub download_sources: DownloadSources,
    pub search_sort: SearchSort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output_device: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        let music = directories::UserDirs::new()
            .map(|dirs| {
                dirs.audio_dir()
                    .unwrap_or(dirs.home_dir())
                    .join("MusicDesk")
            })
            .unwrap_or_else(|| PathBuf::from("MusicDesk"));
        Self {
            plugin_match_capability: None,
            ai_models: Vec::new(),
            ai_default_model: None,
            close_to_tray: false,
            auto_update: true,
            plugin_market_url: None,
            download_concurrency: 4,
            match_concurrency: 6,
            download_connections: 4,
            workbench_default_parallelism: 4,
            download_directory: music,
            download_filename_template: crate::domain::DEFAULT_DOWNLOAD_TEMPLATE.into(),
            download_folder_mode: DownloadFolderMode::Flat,
            auto_tag_downloads: false,
            auto_tag_new_files: false,
            lyric_sources: SourceSet::from_legacy(
                [
                    true, true, true, true, true, true, true, true, true, true, false,
                ],
                [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            ),
            tag_sources: SourceSet::from_legacy(
                [
                    true, true, true, true, true, true, true, true, true, false, false,
                ],
                [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            ),
            lyric_follow_playback: true,
            lyric_prefer_word: true,
            lyric_input_latency_ms: 0,
            lyric_translation: true,
            lyric_romanization: false,
            lyric_auto_simplify: false,
            lyric_strip_credits: false,
            match_fields: std::array::from_fn(|i| [0, 1, 2, 3, 8].contains(&i)),
            overwrite_existing_tags: false,
            library_directory: None,
            library_folders: Vec::new(),
            library_group_by_folder: false,
            embed_lyrics: true,
            save_sidecar_lrc: true,
            appearance: Appearance::System,
            theme_preset: ThemePreset::QuietFrost,
            glass_scope: GlassScope::FullWindow,
            sidebar_opacity: default_sidebar_opacity(),
            canvas_opacity: default_canvas_opacity(),
            glass_sidebar: true,
            backdrop_material: BackdropMaterial::Acrylic,
            animations_enabled: true,
            sidebar_open: true,
            sidebar_width: 240.,
            window_maximized: false,
            window_width: None,
            window_height: None,
            library_grid: true,
            library_double_click_matches: true,
            library_sort: LibrarySort::Filename,
            library_sort_descending: false,
            download_sources: DownloadSources::default(),
            search_sort: SearchSort::Source,
            audio_output_device: None,
        }
    }
}

fn default_sidebar_opacity() -> u8 {
    28
}

fn default_canvas_opacity() -> u8 {
    64
}

impl AppSettings {
    /// Keep the legacy fields in sync before they're used as import defaults.
    pub(crate) fn sync_library_folder_fields(&mut self) {
        self.library_directory = self
            .library_folders
            .first()
            .map(|folder| folder.path.clone());
        self.auto_tag_new_files = self.library_folders.iter().any(|folder| folder.auto_match);
    }

    pub fn sync_visuals(&self, active: Option<crate::backdrop::BackdropStrategy>) {
        crate::ui::tokens::set_theme_preset(self.theme_preset);
        let scope = if self.effective_backdrop().is_translucent() {
            self.glass_scope
        } else {
            GlassScope::Off
        };
        let (scope, sidebar) = active.map_or((scope, self.sidebar_opacity), |strategy| {
            strategy.glass(scope, self.sidebar_opacity)
        });
        crate::ui::tokens::set_glass_config(scope, sidebar, self.canvas_opacity);
    }

    pub fn effective_backdrop(&self) -> BackdropMaterial {
        if self.glass_scope == GlassScope::Off {
            BackdropMaterial::Solid
        } else {
            self.backdrop_material
        }
    }

    pub fn set_glass_scope(&mut self, scope: GlassScope) {
        self.glass_scope = scope;
        self.glass_sidebar = scope != GlassScope::Off;
        if self.glass_sidebar && !self.backdrop_material.is_translucent() {
            self.backdrop_material = BackdropMaterial::Acrylic;
        }
    }

    pub fn set_backdrop_material(&mut self, material: BackdropMaterial) {
        self.backdrop_material = material;
        if !material.is_translucent() {
            self.set_glass_scope(GlassScope::Off);
        } else if self.glass_scope == GlassScope::Off {
            self.set_glass_scope(GlassScope::FullWindow);
        }
    }

    fn normalize_glass(&mut self) {
        // Disabling the scope retains the last translucent material across restarts.
        if !self.glass_sidebar || !self.backdrop_material.is_translucent() {
            self.set_glass_scope(GlassScope::Off);
        } else {
            self.set_glass_scope(self.glass_scope);
        }
        self.sidebar_opacity = self.sidebar_opacity.clamp(8, 90);
        self.canvas_opacity = self.canvas_opacity.clamp(20, 98);
    }
}

/// Keep at least 500px for the main workspace, even on a narrow window.
pub fn sidebar_width(requested: f32, window_width: f32) -> f32 {
    let maximum = (window_width - 500.).clamp(200., 360.);
    if requested.is_finite() {
        requested.clamp(200., maximum)
    } else {
        240_f32.min(maximum)
    }
}

/// Unit tests must never load the user's installed plugins or accounts.
/// Debug UI probes can still opt into a specific isolated directory.
pub(crate) fn test_data_directory() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(directory) = std::env::var_os("MUSICDESK_TEST_DATA_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(directory));
    }
    if cfg!(test) {
        static TEST_ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        return Some(
            TEST_ROOT
                .get_or_init(|| {
                    std::env::temp_dir().join(format!(
                        "musicdesk-tests-{}-{:016x}",
                        std::process::id(),
                        rand::random::<u64>()
                    ))
                })
                .clone(),
        );
    }
    None
}

pub fn settings_path() -> PathBuf {
    if let Some(directory) = test_data_directory() {
        return directory.join("settings.json");
    }
    ProjectDirs::from("com", "MusicDesk", "MusicDesk")
        .map(|dirs| dirs.config_dir().join("settings.json"))
        .unwrap_or_else(|| PathBuf::from("settings.json"))
}

pub fn load_settings() -> AppSettings {
    let mut settings: AppSettings = fs::read(settings_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .map(|mut value| {
            migrate_legacy_sources(&mut value);
            serde_json::from_value::<AppSettings>(value).unwrap_or_default()
        })
        .unwrap_or_default();

    settings.lyric_input_latency_ms = settings.lyric_input_latency_ms.clamp(-500, 500);
    settings.normalize_glass();
    settings.download_concurrency = settings.download_concurrency.clamp(1, 32);
    settings.match_concurrency = settings.match_concurrency.clamp(1, 32);
    settings.download_connections = settings.download_connections.clamp(1, 16);
    settings.workbench_default_parallelism = settings.workbench_default_parallelism.clamp(1, 64);
    settings.sidebar_width = sidebar_width(settings.sidebar_width, 1400.);
    settings.window_width = settings
        .window_width
        .filter(|w| w.is_finite() && (820.0..=4096.0).contains(w));
    settings.window_height = settings
        .window_height
        .filter(|h| h.is_finite() && (560.0..=2160.0).contains(h));
    settings.audio_output_device = settings
        .audio_output_device
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    if settings.library_folders.is_empty()
        && let Some(path) = settings.library_directory.clone()
    {
        settings.library_folders.push(LibraryFolder {
            path,
            auto_scan: true,
            auto_match: settings.auto_tag_new_files,
        });
    }
    let mut seen = std::collections::HashSet::new();
    settings
        .library_folders
        .retain(|folder| seen.insert(folder.path.clone()));
    settings.sync_library_folder_fields();
    settings
}

/// Defaults used when a legacy array is shorter than the current source count.
const DEFAULT_TAG_ENABLED: [bool; 11] = [
    true, true, true, true, true, true, true, true, true, false, false,
];
const DEFAULT_LYRIC_ENABLED: [bool; 11] = [
    true, true, true, true, true, true, true, true, true, true, false,
];

fn pad_bools(values: &[bool], defaults: [bool; 11]) -> [bool; 11] {
    std::array::from_fn(|index| values.get(index).copied().unwrap_or(defaults[index]))
}

/// Pads a short order with the remaining indices so it stays a permutation.
fn pad_order(values: &[usize]) -> [usize; 11] {
    let mut order = [0usize; 11];
    let mut seen = [false; 11];
    let mut next = 0;
    for source in values.iter().copied().chain(0..11) {
        if source < 11 && !seen[source] {
            seen[source] = true;
            order[next] = source;
            next += 1;
        }
    }
    order
}

/// Old configs stored each source family as two arrays; rewrite them into the
/// per-source policy object before deserialising.
fn migrate_source_pair(
    object: &mut serde_json::Map<String, serde_json::Value>,
    enabled_key: &str,
    order_key: &str,
    defaults: [bool; 11],
) {
    let Some(enabled) = object.get(enabled_key) else {
        return;
    };
    if !enabled.is_array() {
        return;
    }
    let enabled = serde_json::from_value::<Vec<bool>>(enabled.clone()).unwrap_or_default();
    let order = object
        .remove(order_key)
        .and_then(|value| serde_json::from_value::<Vec<usize>>(value).ok())
        .unwrap_or_default();
    object.insert(
        enabled_key.into(),
        serde_json::json!({
            "enabled": pad_bools(&enabled, defaults),
            "order": pad_order(&order),
        }),
    );
}

fn migrate_legacy_sources(value: &mut serde_json::Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if !object.contains_key("download_sources") {
        let enabled = object.remove("enabled_sources");
        let order = object.remove("source_order");
        if enabled.is_some() || order.is_some() {
            let enabled = enabled
                .and_then(|value| serde_json::from_value::<[bool; 3]>(value).ok())
                .unwrap_or([true; 3]);
            let order = order
                .and_then(|value| serde_json::from_value::<[usize; 3]>(value).ok())
                .unwrap_or([0, 1, 2]);
            object.insert(
                "download_sources".into(),
                serde_json::json!({ "enabled": enabled, "order": order }),
            );
        }
    }
    migrate_source_pair(
        object,
        "tag_sources",
        "tag_source_order",
        DEFAULT_TAG_ENABLED,
    );
    migrate_source_pair(
        object,
        "lyric_sources",
        "lyric_source_order",
        DEFAULT_LYRIC_ENABLED,
    );
}
// UI preferences can be saved off-thread. Reserve their order on the UI
// thread so a late worker can never overwrite a newer save or the exit flush.
#[derive(Default)]
struct SaveOrder {
    latest: std::sync::atomic::AtomicU64,
    writer: std::sync::Mutex<()>,
}

impl SaveOrder {
    fn reserve(&self) -> u64 {
        self.latest
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            .wrapping_add(1)
    }

    fn write(&self, ticket: u64, write: impl FnOnce() -> Result<()>) -> Result<()> {
        let _writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        if self.latest.load(std::sync::atomic::Ordering::SeqCst) != ticket {
            return Ok(());
        }
        write()
    }
}

static SAVES: std::sync::LazyLock<SaveOrder> = std::sync::LazyLock::new(SaveOrder::default);

pub(crate) fn pending_view_save(
    settings: AppSettings,
) -> impl FnOnce() -> Result<()> + Send + 'static {
    let ticket = SAVES.reserve();
    move || SAVES.write(ticket, || write_settings(&settings))
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    SAVES.write(SAVES.reserve(), || write_settings(settings))
}

fn write_settings(settings: &AppSettings) -> Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut compatible = settings.clone();
    compatible.sync_library_folder_fields();
    crate::atomic_file::write_atomic(&path, &serde_json::to_vec_pretty(&compatible)?)?;
    Ok(())
}

pub fn load_api_key() -> Option<String> {
    if test_data_directory().is_some() {
        return None;
    }
    keyring::Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
        .ok()?
        .get_password()
        .ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn removing_a_folder_updates_the_next_import_defaults() {
        let mut settings = super::AppSettings {
            library_folders: vec![
                super::LibraryFolder {
                    path: "first".into(),
                    auto_match: true,
                    ..Default::default()
                },
                super::LibraryFolder {
                    path: "second".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        settings.sync_library_folder_fields();
        assert!(settings.auto_tag_new_files);
        settings.library_folders.remove(0);
        settings.sync_library_folder_fields();
        assert!(!settings.auto_tag_new_files);
        assert_eq!(
            settings.library_directory.as_deref(),
            Some(std::path::Path::new("second"))
        );
        settings.library_folders.clear();
        settings.sync_library_folder_fields();
        assert!(settings.library_directory.is_none());
    }

    #[test]
    fn a_late_view_save_cannot_overwrite_an_exit_save() {
        let order = super::SaveOrder::default();
        let first = order.reserve();
        let exit = order.reserve();
        let mut writes = Vec::new();
        order
            .write(exit, || {
                writes.push(exit);
                Ok(())
            })
            .unwrap();
        order
            .write(first, || {
                writes.push(first);
                Ok(())
            })
            .unwrap();
        assert_eq!(writes, [exit]);
    }

    use super::*;

    #[test]
    fn glass_scope_and_material_stay_consistent_after_reopening() {
        let mut settings = AppSettings::default();
        settings.set_backdrop_material(BackdropMaterial::MicaAlt);
        settings.set_glass_scope(GlassScope::Off);
        assert_eq!(settings.effective_backdrop(), BackdropMaterial::Solid);
        assert!(!settings.glass_sidebar);
        let mut restored: AppSettings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        restored.normalize_glass();
        restored.set_glass_scope(GlassScope::SidebarOnly);
        assert_eq!(restored.effective_backdrop(), BackdropMaterial::MicaAlt);
        assert!(restored.glass_sidebar);
        restored.set_backdrop_material(BackdropMaterial::Solid);
        assert_eq!(restored.glass_scope, GlassScope::Off);
        restored.set_glass_scope(GlassScope::FullWindow);
        assert_eq!(restored.effective_backdrop(), BackdropMaterial::Acrylic);
        restored.set_glass_scope(GlassScope::Off);
        restored.set_backdrop_material(BackdropMaterial::Mica);
        assert_eq!(restored.glass_scope, GlassScope::FullWindow);
        assert_eq!(restored.effective_backdrop(), BackdropMaterial::Mica);
    }

    #[test]
    fn legacy_disabled_glass_and_invalid_opacities_are_normalized() {
        let mut settings: AppSettings = serde_json::from_str(
            r#"{"glass_sidebar":false,"sidebar_opacity":250,"canvas_opacity":0}"#,
        )
        .unwrap();
        settings.normalize_glass();
        assert_eq!(settings.glass_scope, GlassScope::Off);
        assert_eq!(settings.effective_backdrop(), BackdropMaterial::Solid);
        assert_eq!(
            (settings.sidebar_opacity, settings.canvas_opacity),
            (90, 20)
        );
        settings.set_glass_scope(GlassScope::SidebarOnly);
        assert_eq!(settings.effective_backdrop(), BackdropMaterial::Acrylic);
    }

    #[test]
    fn legacy_download_source_arrays_migrate_into_policies() {
        let mut value: serde_json::Value =
            serde_json::from_str(r#"{"enabled_sources":[true,false,true],"source_order":[2,1,0]}"#)
                .unwrap();
        migrate_legacy_sources(&mut value);
        let settings: AppSettings = serde_json::from_value(value).unwrap();
        assert!(settings.download_sources.enabled(0));
        assert!(!settings.download_sources.enabled(1));
        assert!(settings.download_sources.enabled(2));
        assert_eq!(settings.download_sources.order(), [2, 1, 0]);
        let saved = serde_json::to_value(&settings).unwrap();
        assert!(
            saved.get("enabled_sources").is_none(),
            "the legacy arrays must not be written again"
        );
        assert!(saved.get("download_sources").is_some());
    }
    #[test]
    fn existing_settings_keep_download_preferences_and_gain_ui_defaults() {
        let settings: AppSettings = serde_json::from_str(
            r#"{"auto_tag_downloads":true,"embed_lyrics":false,"save_sidecar_lrc":true}"#,
        )
        .unwrap();
        assert!(settings.auto_tag_downloads);
        assert_eq!(settings.download_filename_template, "{title}-{artist}");
        assert_eq!(settings.download_folder_mode, DownloadFolderMode::Flat);
        assert!(!settings.overwrite_existing_tags);
        assert_eq!(
            settings.match_fields,
            [
                true, true, true, true, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false
            ]
        );
        assert_eq!(settings.download_sources.order(), [0, 1, 2]);
        assert_eq!(settings.search_sort, SearchSort::Source);
        assert!(!settings.embed_lyrics);
        assert_eq!(settings.appearance, Appearance::System);
        assert!(settings.glass_sidebar);
        assert!(settings.animations_enabled);
        assert!(settings.sidebar_open);
        assert!(settings.library_grid);
        assert!(settings.library_double_click_matches);
        assert_eq!(settings.sidebar_width, 240.);
    }

    #[test]
    fn sidebar_keeps_workspace_visible_and_rejects_invalid_widths() {
        assert_eq!(sidebar_width(360., 820.), 320.);
        assert_eq!(sidebar_width(120., 1180.), 200.);
        assert_eq!(sidebar_width(800., 1180.), 360.);
        assert_eq!(sidebar_width(f32::NAN, 820.), 240.);
        assert_eq!(sidebar_width(f32::INFINITY, 820.), 240.);
    }
    #[test]
    fn explicit_appearance_overrides_system_and_preferences_round_trip() {
        assert!(Appearance::System.is_dark(true));
        assert!(!Appearance::System.is_dark(false));
        assert!(!Appearance::Light.is_dark(true));
        assert!(Appearance::Dark.is_dark(false));
        let settings = AppSettings {
            appearance: Appearance::Dark,
            glass_sidebar: false,
            animations_enabled: false,
            sidebar_open: false,
            sidebar_width: 312.,
            library_grid: false,
            library_double_click_matches: false,
            ..Default::default()
        };
        let restored: AppSettings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.appearance, Appearance::Dark);
        assert!(!restored.glass_sidebar);
        assert!(!restored.animations_enabled);
        assert!(!restored.sidebar_open);
        assert_eq!(restored.sidebar_width, 312.);
        assert!(!restored.library_grid);
        assert!(!restored.library_double_click_matches);
    }
}

pub fn load_lrcshare_key() -> Option<String> {
    if test_data_directory().is_some() {
        return None;
    }
    keyring::Entry::new("MusicDesk", "lrcshare")
        .ok()?
        .get_password()
        .ok()
        .filter(|s| !s.trim().is_empty())
}
pub fn save_lrcshare_key(key: &str) -> Result<()> {
    if test_data_directory().is_some() {
        anyhow::bail!("隔离验收不写入个人凭据");
    }
    let entry = keyring::Entry::new("MusicDesk", "lrcshare")?;
    if key.trim().is_empty() {
        let _ = entry.delete_credential();
    } else {
        entry.set_password(key.trim())?;
    }
    Ok(())
}

#[cfg(test)]
mod tag_settings_tests {
    use super::*;
    #[test]
    fn match_field_selection_and_overwrite_policy_survive_restart() {
        let original = AppSettings {
            lyric_sources: SourceSet::from_legacy(
                DEFAULT_LYRIC_ENABLED,
                [2, 0, 1, 4, 3, 5, 6, 7, 8, 9, 10],
            ),
            lyric_translation: false,
            lyric_romanization: true,
            lyric_prefer_word: false,
            overwrite_existing_tags: true,
            match_fields: [
                false, false, false, true, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false,
            ],
            ..Default::default()
        };
        let stored = serde_json::to_vec(&original).unwrap();
        let reloaded: AppSettings = serde_json::from_slice(&stored).unwrap();
        assert!(reloaded.overwrite_existing_tags);
        assert_eq!(reloaded.match_fields, original.match_fields);
        assert_eq!(
            reloaded.lyric_sources.order(),
            [2, 0, 1, 4, 3, 5, 6, 7, 8, 9, 10]
        );
        assert!(!reloaded.lyric_translation);
        assert!(reloaded.lyric_romanization);
        assert!(!reloaded.lyric_prefer_word);
    }
}

fn deserialize_fields<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<[bool; 22], D::Error> {
    let v = <Vec<bool> as serde::Deserialize>::deserialize(d)?;
    Ok(std::array::from_fn(|i| v.get(i).copied().unwrap_or(false)))
}
#[cfg(test)]
mod migration_tests {
    use super::{AppSettings, migrate_legacy_sources};

    fn load(text: &str) -> AppSettings {
        let mut value: serde_json::Value = serde_json::from_str(text).unwrap();
        migrate_legacy_sources(&mut value);
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn old_field_and_source_arrays_migrate_without_resetting_preferences() {
        let s = load(
            r#"{"match_fields":[false,true,false,true,false,false,false,false,true],"lyric_sources":[false,true,false,true,false],"lyric_source_order":[2,1,4,0,3],"auto_tag_downloads":true}"#,
        );
        assert!(s.auto_tag_downloads);
        assert!(!s.match_fields[0]);
        assert!(s.match_fields[1]);
        assert!(s.match_fields[9..].iter().all(|v| !*v));
        assert_eq!(&s.lyric_sources.order()[..5], &[2, 1, 4, 0, 3]);
        assert_eq!(s.lyric_sources.order()[10], 10);
        assert!(!s.lyric_sources.enabled(10));
    }
}

#[cfg(test)]
mod independent_source_tests {
    use super::{AppSettings, migrate_legacy_sources};

    fn load(text: &str) -> AppSettings {
        let mut value: serde_json::Value = serde_json::from_str(text).unwrap();
        migrate_legacy_sources(&mut value);
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn tag_settings_are_independent_and_migrate_missing_keys() {
        let old = load(
            r#"{"lyric_sources":[false,false,false,false,false],"lyric_source_order":[2,0,1,4,3]}"#,
        );
        assert!(old.tag_sources.enabled(0));
        assert!(!old.tag_sources.enabled(9));
        assert_eq!(old.tag_sources.order()[0], 0);
        let mut s = old;
        s.tag_sources.set_enabled(1, false);
        s.tag_sources.swap(0, 2);
        s.lyric_follow_playback = false;
        let restored: AppSettings =
            serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(!restored.tag_sources.enabled(1));
        assert_eq!(restored.tag_sources.order()[0], 2);
        assert_eq!(restored.lyric_sources.order()[0], 2);
        assert!(!restored.lyric_sources.enabled(0));
        assert!(!restored.lyric_follow_playback);
    }

    #[test]
    fn audio_output_device_deserializes_and_normalizes_whitespace() {
        let default_settings: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(default_settings.audio_output_device, None);
        let with_device: AppSettings =
            serde_json::from_str(r#"{"audio_output_device":"  Headphones  "}"#).unwrap();
        assert_eq!(
            with_device
                .audio_output_device
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            Some("Headphones")
        );
        let blank: AppSettings = serde_json::from_str(r#"{"audio_output_device":"   "}"#).unwrap();
        assert!(
            blank
                .audio_output_device
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        );
    }
}
