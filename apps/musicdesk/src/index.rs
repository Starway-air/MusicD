//! Persistent library index backed by SQLite.
//!
//! The filesystem stays authoritative: every row is only a cache of the tags that
//! were read at a given (size, mtime). If the file changed, the row is ignored and
//! the scanner reads the file again. Deleting the database is always safe.

use crate::library::{LibraryTrack, TrackMetadata};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const SCHEMA_VERSION: i64 = 1;

/// Metadata snapshot stored for a file whose size and mtime still match.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct CachedMetadata {
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    lyrics: String,
    genre: String,
    year: String,
    track_number: String,
    #[serde(default)]
    extra: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    has_cover: bool,
}

impl CachedMetadata {
    fn from_metadata(metadata: &TrackMetadata) -> Self {
        Self {
            title: metadata.title.clone(),
            artist: metadata.artist.clone(),
            album: metadata.album.clone(),
            album_artist: metadata.album_artist.clone(),
            lyrics: metadata.lyrics.clone(),
            genre: metadata.genre.clone(),
            year: metadata.year.clone(),
            track_number: metadata.track_number.clone(),
            extra: metadata.extra.clone(),
            has_cover: metadata.has_cover,
        }
    }

    fn into_metadata(self) -> TrackMetadata {
        TrackMetadata {
            title: self.title,
            artist: self.artist,
            album: self.album,
            album_artist: self.album_artist,
            lyrics: self.lyrics,
            genre: self.genre,
            year: self.year,
            track_number: self.track_number,
            extra: self.extra,
            has_cover: self.has_cover,
            cover: None,
        }
    }
}

/// One cached file entry.
struct CachedTrack {
    metadata: CachedMetadata,
    duration_seconds: u64,
    writable: bool,
}

/// SQLite-backed tag cache for the library.
pub(crate) struct LibraryIndex {
    connection: Connection,
}

impl LibraryIndex {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)
            .with_context(|| format!("无法打开曲库索引 {}", path.display()))?;
        let index = Self { connection };
        index.migrate()?;
        Ok(index)
    }

    /// Opens the index in the app data directory; failures are not fatal.
    pub(crate) fn open_default() -> Option<Self> {
        let path = crate::settings::settings_path().with_file_name("library-index.sqlite");
        Self::open(&path).ok()
    }

    fn migrate(&self) -> Result<()> {
        let version: i64 = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version >= SCHEMA_VERSION {
            return Ok(());
        }
        self.connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS tracks (
                path TEXT PRIMARY KEY,
                size INTEGER NOT NULL,
                modified INTEGER NOT NULL,
                metadata TEXT NOT NULL,
                duration INTEGER NOT NULL,
                writable INTEGER NOT NULL
            );",
        )?;
        self.connection
            .pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(())
    }

    fn cached(&self, path: &Path, size: u64, modified: u128) -> Option<CachedTrack> {
        let path_key = path.to_string_lossy();
        let row = self
            .connection
            .query_row(
                "SELECT metadata, duration, writable FROM tracks
                 WHERE path = ?1 AND size = ?2 AND modified = ?3",
                params![path_key.as_ref(), size as i64, modified as i64],
                |row| {
                    let metadata: String = row.get(0)?;
                    let duration: i64 = row.get(1)?;
                    let writable: i64 = row.get(2)?;
                    Ok((metadata, duration, writable))
                },
            )
            .optional()
            .ok()
            .flatten()?;
        let metadata: CachedMetadata = serde_json::from_str(&row.0).ok()?;
        Some(CachedTrack {
            metadata,
            duration_seconds: row.1.max(0) as u64,
            writable: row.2 != 0,
        })
    }

    fn store(&self, path: &Path, size: u64, modified: u128, track: &LibraryTrack) -> Result<()> {
        let metadata = serde_json::to_string(&CachedMetadata::from_metadata(&track.metadata))?;
        self.connection.execute(
            "INSERT INTO tracks (path, size, modified, metadata, duration, writable)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET
                size = excluded.size,
                modified = excluded.modified,
                metadata = excluded.metadata,
                duration = excluded.duration,
                writable = excluded.writable",
            params![
                path.to_string_lossy().as_ref(),
                size as i64,
                modified as i64,
                metadata,
                track.duration_seconds as i64,
                i64::from(track.writable),
            ],
        )?;
        Ok(())
    }

    /// Drops rows for files that no longer exist in the scanned set.
    fn prune(&self, alive: &HashSet<PathBuf>) -> Result<usize> {
        let mut statement = self.connection.prepare("SELECT path FROM tracks")?;
        let mut rows = statement.query([])?;
        let mut stale = Vec::new();
        while let Some(row) = rows.next()? {
            let path = PathBuf::from(row.get::<_, String>(0)?);
            if !alive.contains(&path) {
                stale.push(path);
            }
        }
        drop(rows);
        drop(statement);
        for path in &stale {
            self.connection.execute(
                "DELETE FROM tracks WHERE path = ?1",
                params![path.to_string_lossy().as_ref()],
            )?;
        }
        Ok(stale.len())
    }

    #[cfg(test)]
    pub(crate) fn row_count(&self) -> i64 {
        self.connection
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap_or(0)
    }
}

/// Index handle shared between the scanner and the UI thread.
pub(crate) type SharedIndex = std::sync::Arc<std::sync::Mutex<LibraryIndex>>;

/// Restores a track from the index when the file still matches, else `None`.
pub(crate) fn cached_track(
    index: Option<&SharedIndex>,
    path: &Path,
    size: u64,
    modified: u128,
    modified_time: u64,
    created_time: u64,
) -> Option<LibraryTrack> {
    let index = index?;
    let cached = index.lock().ok()?.cached(path, size, modified)?;
    Some(LibraryTrack {
        path: path.to_owned(),
        metadata: cached.metadata.into_metadata(),
        duration_seconds: cached.duration_seconds,
        writable: cached.writable,
        modified_time,
        created_time,
    })
}

/// Writes one freshly read track into the index.
pub(crate) fn store_track(
    index: Option<&SharedIndex>,
    path: &Path,
    size: u64,
    modified: u128,
    track: &LibraryTrack,
) {
    if let Some(index) = index
        && let Ok(index) = index.lock()
    {
        let _ = index.store(path, size, modified, track);
    }
}

/// Removes rows for files that vanished from the scanned folders.
pub(crate) fn prune_missing(index: Option<&SharedIndex>, alive: &HashSet<PathBuf>) {
    if let Some(index) = index
        && let Ok(index) = index.lock()
    {
        let _ = index.prune(alive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db() -> PathBuf {
        std::env::temp_dir().join(format!(
            "musicdesk-index-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn track(path: &Path, title: &str) -> LibraryTrack {
        LibraryTrack {
            path: path.to_owned(),
            metadata: TrackMetadata {
                title: title.into(),
                artist: "Artist".into(),
                has_cover: true,
                ..Default::default()
            },
            duration_seconds: 213,
            writable: true,
            modified_time: 7,
            created_time: 9,
        }
    }

    #[test]
    fn unchanged_files_are_restored_and_changed_files_are_not() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let path = Path::new("track.mp3");
        index.store(path, 100, 5, &track(path, "First")).unwrap();
        let cached = index.cached(path, 100, 5).expect("matching fingerprint");
        let restored = cached.metadata.into_metadata();
        assert_eq!(restored.title, "First");
        assert!(restored.has_cover);
        assert!(restored.cover.is_none());
        assert!(index.cached(path, 101, 5).is_none(), "size changed");
        assert!(index.cached(path, 100, 6).is_none(), "mtime changed");
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn storing_the_same_path_updates_the_row() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let path = Path::new("track.mp3");
        index.store(path, 100, 5, &track(path, "First")).unwrap();
        index.store(path, 200, 6, &track(path, "Second")).unwrap();
        assert_eq!(index.row_count(), 1);
        let restored = index.cached(path, 200, 6).unwrap().metadata.into_metadata();
        assert_eq!(restored.title, "Second");
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn pruning_drops_files_that_left_the_library() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let kept = Path::new("kept.mp3");
        let gone = Path::new("gone.mp3");
        index.store(kept, 1, 1, &track(kept, "Kept")).unwrap();
        index.store(gone, 1, 1, &track(gone, "Gone")).unwrap();
        let alive = HashSet::from([kept.to_path_buf()]);
        assert_eq!(index.prune(&alive).unwrap(), 1);
        assert_eq!(index.row_count(), 1);
        assert!(index.cached(kept, 1, 1).is_some());
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn reopening_keeps_the_cache_and_a_deleted_file_rebuilds_it() {
        let db = temp_db().with_extension("sqlite");
        {
            let index = LibraryIndex::open(&db).unwrap();
            index
                .store(Path::new("a.mp3"), 3, 4, &track(Path::new("a.mp3"), "A"))
                .unwrap();
        }
        {
            let index = LibraryIndex::open(&db).unwrap();
            assert_eq!(index.row_count(), 1);
        }
        std::fs::remove_file(&db).ok();
        let index = LibraryIndex::open(&db).unwrap();
        assert_eq!(index.row_count(), 0, "a deleted index rebuilds empty");
        std::fs::remove_file(db).ok();
    }
}
