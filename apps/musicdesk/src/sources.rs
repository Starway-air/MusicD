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
/// works with per-source policies. Length-tolerant so migrations can fill gaps.
#[derive(Serialize, Deserialize)]
struct SourceSetWire {
    #[serde(default)]
    enabled: Vec<bool>,
    #[serde(default)]
    order: Vec<usize>,
}

/// Capability policies for one source family, indexed like its label table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SourceSetWire", into = "SourceSetWire")]
pub(crate) struct SourceSet<const N: usize> {
    policies: [Policy; N],
}

impl<const N: usize> Default for SourceSet<N> {
    fn default() -> Self {
        Self::from_legacy([true; N], std::array::from_fn(|index| index))
    }
}

impl<const N: usize> SourceSet<N> {
    /// Builds policies from the legacy arrays, sanitising a broken order.
    pub(crate) fn from_legacy(enabled: [bool; N], order: [usize; N]) -> Self {
        let order = normalized_order(&order);
        let mut policies = [Policy {
            enabled: true,
            priority: 0,
        }; N];
        for (index, policy) in policies.iter_mut().enumerate() {
            let position = order
                .iter()
                .position(|source| *source == index)
                .unwrap_or(index);
            *policy = Policy {
                enabled: enabled.get(index).copied().unwrap_or(true),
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

    pub(crate) fn set_enabled(&mut self, index: usize, enabled: bool) {
        if let Some(policy) = self.policies.get_mut(index) {
            policy.enabled = enabled;
        }
    }

    pub(crate) fn toggle(&mut self, index: usize) {
        if let Some(policy) = self.policies.get_mut(index) {
            policy.enabled = !policy.enabled;
        }
    }

    pub(crate) fn any_enabled(&self) -> bool {
        self.policies.iter().any(|policy| policy.enabled)
    }

    /// Swaps the priority of two source indices; used by the source reorder UI.
    #[cfg(test)]
    pub(crate) fn swap(&mut self, left: usize, right: usize) {
        if self.policies.get(left).is_some() && self.policies.get(right).is_some() {
            let left_priority = self.policies[left].priority;
            let right_priority = self.policies[right].priority;
            self.policies[left].priority = right_priority;
            self.policies[right].priority = left_priority;
        }
    }

    pub(crate) fn enabled_count(&self) -> usize {
        self.policies.iter().filter(|policy| policy.enabled).count()
    }

    pub(crate) fn enabled_array(&self) -> [bool; N] {
        std::array::from_fn(|index| self.enabled(index))
    }

    /// Source indices from most to least preferred.
    pub(crate) fn order(&self) -> [usize; N] {
        let mut order: [usize; N] = std::array::from_fn(|index| index);
        order.sort_by_key(|index| self.policy(*index).priority);
        order
    }
}

impl<const N: usize> From<SourceSetWire> for SourceSet<N> {
    fn from(wire: SourceSetWire) -> Self {
        let enabled: [bool; N] =
            std::array::from_fn(|index| wire.enabled.get(index).copied().unwrap_or(true));
        let order: [usize; N] =
            std::array::from_fn(|index| wire.order.get(index).copied().unwrap_or(index));
        Self::from_legacy(enabled, order)
    }
}

impl<const N: usize> From<SourceSet<N>> for SourceSetWire {
    fn from(sources: SourceSet<N>) -> Self {
        Self {
            enabled: sources.enabled_array().to_vec(),
            order: sources.order().to_vec(),
        }
    }
}

fn normalized_order<const N: usize>(order: &[usize; N]) -> [usize; N] {
    let mut normalized = [0; N];
    let mut seen = [false; N];
    let mut next = 0;
    for source in order.iter().copied().chain(0..N) {
        if source < N && !seen[source] {
            seen[source] = true;
            normalized[next] = source;
            next += 1;
        }
    }
    normalized
}

/// Download capability policies (three built-in sources).
pub(crate) type DownloadSources = SourceSet<DOWNLOAD_SOURCE_COUNT>;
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
    fn broken_orders_keep_valid_entries_and_append_the_rest() {
        let sources = DownloadSources::from_legacy([true; 3], [1, 1, 8]);
        assert_eq!(sources.order(), [1, 0, 2]);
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
