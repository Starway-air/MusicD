//! Stable source identities and capability policies.
//!
//! Built-in sources used to be addressed by array index (`enabled_sources[i]`,
//! `source_order[i]`). The index is still how the UI and providers are wired,
//! but the settings now store an explicit policy per stable id so that adding a
//! source no longer means changing array lengths, migrations and the UI at once.
//!
//! This module starts with the download capability; tag/lyric/cover sources
//! follow the same shape in a later step.

use serde::{Deserialize, Serialize};

/// One source's policy for one capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Policy {
    pub enabled: bool,
    /// Position in the preference order; smaller wins.
    pub priority: u8,
}

/// A built-in download source: display label plus the platform key used by songs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DownloadSource {
    pub label: &'static str,
    pub platform: &'static str,
}

pub(crate) const DOWNLOAD_SOURCES: [DownloadSource; 3] = [
    DownloadSource {
        label: "网易云音乐",
        platform: "netease",
    },
    DownloadSource {
        label: "QQ 音乐",
        platform: "qq",
    },
    DownloadSource {
        label: "酷狗音乐",
        platform: "kugou",
    },
];

pub(crate) const DOWNLOAD_SOURCE_COUNT: usize = DOWNLOAD_SOURCES.len();

/// Index of the built-in download source for a platform key.
pub(crate) fn download_index(platform: &str) -> Option<usize> {
    DOWNLOAD_SOURCES
        .iter()
        .position(|source| source.platform == platform)
}

pub(crate) fn download_label(index: usize) -> &'static str {
    DOWNLOAD_SOURCES
        .get(index)
        .map(|source| source.label)
        .unwrap_or("未知来源")
}

/// Wire shape: keeps the readable pair of arrays on disk while the runtime
/// works with per-source policies.
#[derive(Serialize, Deserialize)]
struct DownloadSourcesWire {
    enabled: [bool; 3],
    order: [usize; 3],
}

/// Download capability policies, indexed like `DOWNLOAD_SOURCES`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "DownloadSourcesWire", into = "DownloadSourcesWire")]
pub(crate) struct DownloadSources {
    policies: [Policy; DOWNLOAD_SOURCE_COUNT],
}

impl Default for DownloadSources {
    fn default() -> Self {
        Self::from_legacy([true; 3], [0, 1, 2])
    }
}

impl DownloadSources {
    /// Builds policies from the legacy arrays, sanitising a broken order.
    pub(crate) fn from_legacy(enabled: [bool; 3], order: [usize; 3]) -> Self {
        let order = normalize_order(order);
        let mut policies = [Policy {
            enabled: true,
            priority: 0,
        }; DOWNLOAD_SOURCE_COUNT];
        for (index, policy) in policies.iter_mut().enumerate() {
            let position = order
                .iter()
                .position(|source| *source == index)
                .unwrap_or(index);
            *policy = Policy {
                enabled: enabled[index],
                priority: position as u8,
            };
        }
        Self { policies }
    }

    pub(crate) fn policy(&self, index: usize) -> Policy {
        self.policies.get(index).copied().unwrap_or(Policy {
            enabled: false,
            priority: u8::MAX,
        })
    }

    pub(crate) fn enabled(&self, index: usize) -> bool {
        self.policy(index).enabled
    }

    pub(crate) fn toggle(&mut self, index: usize) {
        if let Some(policy) = self.policies.get_mut(index) {
            policy.enabled = !policy.enabled;
        }
    }

    pub(crate) fn any_enabled(&self) -> bool {
        self.policies.iter().any(|policy| policy.enabled)
    }

    pub(crate) fn enabled_array(&self) -> [bool; 3] {
        std::array::from_fn(|index| self.enabled(index))
    }

    /// Source indices from most to least preferred.
    pub(crate) fn order(&self) -> [usize; 3] {
        let mut order: [usize; 3] = std::array::from_fn(|index| index);
        order.sort_by_key(|index| self.policy(*index).priority);
        order
    }
}

impl From<DownloadSourcesWire> for DownloadSources {
    fn from(wire: DownloadSourcesWire) -> Self {
        Self::from_legacy(wire.enabled, wire.order)
    }
}

impl From<DownloadSources> for DownloadSourcesWire {
    fn from(sources: DownloadSources) -> Self {
        Self {
            enabled: sources.enabled_array(),
            order: sources.order(),
        }
    }
}

fn normalize_order(order: [usize; 3]) -> [usize; 3] {
    if (0..3).all(|index| order.contains(&index)) {
        order
    } else {
        [0, 1, 2]
    }
}

#[cfg(test)]
mod tests {
    use super::{DownloadSources, download_index, download_label};

    #[test]
    fn legacy_arrays_round_trip_through_policies() {
        let sources = DownloadSources::from_legacy([true, false, true], [1, 2, 0]);
        assert!(sources.enabled(0));
        assert!(!sources.enabled(1));
        assert_eq!(sources.order(), [1, 2, 0]);
        assert_eq!(sources.enabled_array(), [true, false, true]);
    }

    #[test]
    fn broken_orders_fall_back_to_source_order() {
        let sources = DownloadSources::from_legacy([true; 3], [1, 1, 8]);
        assert_eq!(sources.order(), [0, 1, 2]);
    }

    #[test]
    fn toggling_is_per_source_and_never_touches_priority() {
        let mut sources = DownloadSources::default();
        sources.toggle(1);
        assert!(!sources.enabled(1));
        assert!(sources.enabled(0));
        assert_eq!(sources.order(), [0, 1, 2]);
    }

    #[test]
    fn platform_keys_map_to_stable_ids() {
        assert_eq!(download_index("netease"), Some(0));
        assert_eq!(download_index("qq"), Some(1));
        assert_eq!(download_index("kugou"), Some(2));
        assert_eq!(download_index("unknown"), None);
        assert_eq!(download_label(1), "QQ 音乐");
        assert_eq!(download_label(9), "未知来源");
    }
}
