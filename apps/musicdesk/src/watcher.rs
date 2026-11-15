//! Persistent successful-match ledger. Failed files remain eligible for later scans.
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fingerprint {
    bytes: u64,
    modified: u128,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Ledger {
    entries: HashMap<PathBuf, Fingerprint>,
}
fn ledger_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("library-matches.json")
}
impl Ledger {
    pub fn load() -> Self {
        std::fs::read(ledger_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn needs_match(&self, path: &Path) -> bool {
        fingerprint(path).is_some_and(|current| self.entries.get(path) != Some(&current))
    }
    pub fn record(&mut self, path: &Path) {
        if let Some(value) = fingerprint(path) {
            self.entries.insert(path.to_owned(), value);
        }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let path = ledger_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }
}
fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Fingerprint {
        bytes: metadata.len(),
        modified: metadata
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    })
}
pub fn stable(path: &Path) -> bool {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|elapsed| elapsed.as_secs() >= 4)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn success_is_tracked_and_external_change_is_detected() {
        let path = std::env::temp_dir().join(format!(
            "musicdesk-ledger-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"a").unwrap();
        let mut ledger = Ledger::default();
        assert!(ledger.needs_match(&path));
        ledger.record(&path);
        assert!(!ledger.needs_match(&path));
        std::fs::write(&path, b"longer").unwrap();
        assert!(ledger.needs_match(&path));
        std::fs::remove_file(path).unwrap();
    }
}

#[derive(Default)]
pub struct Scanner {
    cache: HashMap<PathBuf, (Fingerprint, crate::library::LibraryTrack)>,
    index: Option<crate::index::SharedIndex>,
}
impl Scanner {
    pub fn new(index: Option<crate::index::SharedIndex>) -> Self {
        Self {
            cache: HashMap::new(),
            index,
        }
    }

    pub fn scan_many(
        &mut self,
        roots: &[PathBuf],
    ) -> anyhow::Result<(
        Vec<crate::library::LibraryTrack>,
        std::collections::HashSet<PathBuf>,
    )> {
        let mut paths = Vec::new();
        let mut valid_root = false;
        for root in roots {
            if root.is_dir() {
                collect_paths(root, &mut paths)?;
                valid_root = true;
            }
        }
        if !valid_root && !roots.is_empty() {
            anyhow::bail!("曲库文件夹不可用");
        }
        let mut current = HashMap::new();
        let mut tracks = Vec::new();
        let mut stable_paths = std::collections::HashSet::new();
        paths.sort();
        paths.dedup();
        for path in paths {
            let Some(before) = fingerprint(&path) else {
                continue;
            };
            if let Some((previous, track)) = self.cache.get(&path).filter(|(fp, _)| *fp == before) {
                if stable(&path) {
                    stable_paths.insert(path.clone());
                }
                tracks.push(track.clone());
                current.insert(path, (previous.clone(), track.clone()));
                continue;
            }
            if !stable(&path) {
                continue;
            }
            let times = crate::library::file_times(&path);
            if let Some(track) = crate::index::cached_track(
                self.index.as_ref(),
                &path,
                before.bytes,
                before.modified,
                times.0,
                times.1,
            ) {
                current.insert(path.clone(), (before, track.clone()));
                tracks.push(track);
                continue;
            }
            let track = crate::library::read_track_summary(&path).unwrap_or_else(|_| {
                crate::library::LibraryTrack {
                    path: path.clone(),
                    metadata: Default::default(),
                    duration_seconds: 0,
                    writable: false,
                    modified_time: 0,
                    created_time: 0,
                }
            });
            if fingerprint(&path).as_ref() == Some(&before) {
                crate::index::store_track(
                    self.index.as_ref(),
                    &path,
                    before.bytes,
                    before.modified,
                    &track,
                );
                current.insert(path, (before, track.clone()));
                tracks.push(track);
            }
        }
        self.cache = current;
        let alive: HashSet<PathBuf> = tracks.iter().map(|track| track.path.clone()).collect();
        crate::index::prune_missing(self.index.as_ref(), &alive);
        Ok((tracks, stable_paths))
    }
}
fn collect_paths(root: &Path, result: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            collect_paths(&path, result)?;
        } else if kind.is_file() && crate::domain::supported_audio_path(&path) {
            result.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod scanner_tests {
    use super::*;
    #[test]
    fn requires_two_stable_observations_and_reuses_unchanged_tags() {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-scan-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(SystemTime::now() - std::time::Duration::from_secs(10)),
            )
            .unwrap();
        let mut scanner = Scanner::default();
        let roots = [dir.clone()];
        let (first, stable) = scanner.scan_many(&roots).unwrap();
        assert_eq!(first.len(), 1);
        assert!(stable.is_empty());
        let (_, stable) = scanner.scan_many(&roots).unwrap();
        assert!(stable.contains(&path));
        std::fs::remove_file(&path).unwrap();
        let (tracks, _) = scanner.scan_many(&roots).unwrap();
        assert!(tracks.is_empty());
        assert!(scanner.cache.is_empty());
        std::fs::remove_dir(dir).unwrap();
    }
}

/// OS directory notifications keep an idle library from repeatedly walking the disk.
#[derive(Default)]
pub struct DirectoryWatch {
    root: Option<PathBuf>,
    watcher: Option<notify::RecommendedWatcher>,
    revision: std::sync::Arc<std::sync::atomic::AtomicU64>,
    seen: u64,
    due: Option<std::time::Instant>,
    second_pass: bool,
    last_scan: Option<std::time::Instant>,
}
impl DirectoryWatch {
    pub fn poll(&mut self, root: Option<&Path>, enabled: bool) -> bool {
        use notify::Watcher;
        use std::{
            sync::atomic::Ordering,
            time::{Duration, Instant},
        };
        let root = root.filter(|_| enabled);
        if self.root.as_deref() != root {
            self.watcher = None;
            self.root = root.map(Path::to_owned);
            self.due = None;
            if let Some(root) = root {
                let revision = self.revision.clone();
                if let Ok(mut watcher) =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        if event.is_err()
                            || event.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_)))
                        {
                            revision.fetch_add(1, Ordering::Relaxed);
                        }
                    })
                    && watcher
                        .watch(root, notify::RecursiveMode::Recursive)
                        .is_ok()
                {
                    self.watcher = Some(watcher);
                }
                self.revision.fetch_add(1, Ordering::Relaxed);
            }
        }
        if self.root.is_none() {
            return false;
        }
        let revision = self.revision.load(Ordering::Relaxed);
        if revision != self.seen {
            self.seen = revision;
            self.due = Some(Instant::now() + Duration::from_secs(5));
            self.second_pass = false;
        }
        if self.due.is_some_and(|at| Instant::now() >= at) {
            self.due = if self.second_pass {
                None
            } else {
                Some(Instant::now() + Duration::from_secs(5))
            };
            self.second_pass = true;
            self.last_scan = Some(Instant::now());
            return true;
        }
        // Also retries failed matches and recovers from a missed OS notification.
        if self
            .last_scan
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(300))
        {
            self.last_scan = Some(Instant::now());
            return true;
        }
        false
    }
}

#[cfg(test)]
mod notification_tests {
    use super::*;
    #[test]
    fn notifications_debounce_then_recheck_stability_and_idle_without_scanning() {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-notify-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut watch = DirectoryWatch::default();
        assert!(watch.poll(Some(&dir), true));
        assert!(watch.watcher.is_some());
        assert!(!watch.poll(Some(&dir), true));
        watch.due = Some(std::time::Instant::now());
        assert!(watch.poll(Some(&dir), true));
        assert!(watch.second_pass);
        watch.due = Some(std::time::Instant::now());
        assert!(watch.poll(Some(&dir), true));
        assert!(watch.due.is_none());
        assert!(!watch.poll(Some(&dir), true));
        watch
            .revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(!watch.poll(Some(&dir), true));
        assert!(!watch.second_pass);
        assert!(watch.due.is_some());
        assert!(!watch.poll(Some(&dir), false));
        assert!(watch.watcher.is_none());
        std::fs::remove_dir(dir).unwrap();
    }
}
