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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub download_directory: PathBuf,
    pub auto_tag_downloads: bool,
    pub embed_lyrics: bool,
    pub save_sidecar_lrc: bool,
    pub appearance: Appearance,
    pub glass_sidebar: bool,
    pub sidebar_open: bool,
    pub enabled_sources: [bool; 3],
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
            download_directory: music,
            auto_tag_downloads: false,
            embed_lyrics: true,
            save_sidecar_lrc: true,
            appearance: Appearance::System,
            glass_sidebar: true,
            sidebar_open: true,
            enabled_sources: [true; 3],
        }
    }
}

pub fn settings_path() -> PathBuf {
    ProjectDirs::from("com", "MusicDesk", "MusicDesk")
        .map(|dirs| dirs.config_dir().join("settings.json"))
        .unwrap_or_else(|| PathBuf::from("settings.json"))
}

pub fn load_settings() -> AppSettings {
    fs::read(settings_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec_pretty(settings)?)?;
    Ok(())
}

pub fn save_api_key(key: &str) -> Result<()> {
    keyring::Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)?.set_password(key)?;
    Ok(())
}

pub fn load_api_key() -> Option<String> {
    keyring::Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_ACCOUNT)
        .ok()?
        .get_password()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_settings_keep_download_preferences_and_gain_ui_defaults() {
        let settings: AppSettings = serde_json::from_str(
            r#"{"auto_tag_downloads":true,"embed_lyrics":false,"save_sidecar_lrc":true}"#,
        )
        .unwrap();
        assert!(settings.auto_tag_downloads);
        assert!(!settings.embed_lyrics);
        assert_eq!(settings.appearance, Appearance::System);
        assert!(settings.glass_sidebar);
        assert!(settings.sidebar_open);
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
            sidebar_open: false,
            ..Default::default()
        };
        let restored: AppSettings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.appearance, Appearance::Dark);
        assert!(!restored.glass_sidebar);
        assert!(!restored.sidebar_open);
    }
}
