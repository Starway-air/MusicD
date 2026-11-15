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

const SCHEMA_VERSION: i64 = 2;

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
            );
            -- Trigram indexing keeps CJK subtitles searchable, unlike the
            -- default tokenizer which treats a whole CJK run as one token.
            CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(
                path UNINDEXED,
                title,
                artist,
                album,
                tokenize = 'trigram'
            );",
        )?;
        if version == 1 {
            self.connection.execute_batch(
                "INSERT INTO tracks_fts (path, title, artist, album)
                 SELECT path, '', '', '' FROM tracks
                 WHERE path NOT IN (SELECT path FROM tracks_fts);",
            )?;
        }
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
        self.sync_fts(path)?;
        Ok(())
    }

    /// Mirrors one track into the trigram index after each upsert.
    fn sync_fts(&self, path: &Path) -> Result<()> {
        let path_key = path.to_string_lossy();
        self.connection.execute(
            "DELETE FROM tracks_fts WHERE path = ?1",
            params![path_key.as_ref()],
        )?;
        self.connection.execute(
            "INSERT INTO tracks_fts (path, title, artist, album)
             SELECT path,
                    json_extract(metadata, '$.title'),
                    json_extract(metadata, '$.artist'),
                    json_extract(metadata, '$.album')
             FROM tracks WHERE path = ?1",
            params![path_key.as_ref()],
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
            let path_key = path.to_string_lossy();
            self.connection.execute(
                "DELETE FROM tracks WHERE path = ?1",
                params![path_key.as_ref()],
            )?;
            self.connection.execute(
                "DELETE FROM tracks_fts WHERE path = ?1",
                params![path_key.as_ref()],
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

/// One row returned by a paged or searched query.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndexedTrack {
    pub path: std::path::PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_seconds: u64,
    pub writable: bool,
    pub has_cover: bool,
}

impl LibraryIndex {
    /// One page of tracks ordered by title (then path), for list virtualization.
    ///
    /// Used by the startup hydration: the first page fills the library while the
    /// real scan runs, and a failed scan falls back to these cached rows.
    pub(crate) fn page(&self, offset: usize, limit: usize) -> Result<Vec<IndexedTrack>> {
        let mut statement = self.connection.prepare(
            "SELECT path,
                    json_extract(metadata, '$.title'),
                    json_extract(metadata, '$.artist'),
                    json_extract(metadata, '$.album'),
                    duration,
                    writable,
                    json_extract(metadata, '$.has_cover')
             FROM tracks
             ORDER BY lower(json_extract(metadata, '$.title')), path
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(params![limit.max(1) as i64, offset as i64], |row| {
            Ok(IndexedTrack {
                path: PathBuf::from(row.get::<_, String>(0)?),
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                album: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                duration_seconds: row.get::<_, i64>(4).unwrap_or(0).max(0) as u64,
                writable: false,
                has_cover: false,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Full-text search over title/artist/album, newest-first by path.
    ///
    /// Queries shorter than three characters cannot use the trigram index and
    /// fall back to a LIKE scan.
    pub(crate) fn search(&self, query: &str, limit: usize) -> Result<Vec<IndexedTrack>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 5000) as i64;
        if query.chars().count() >= 3 {
            let mut statement = self.connection.prepare(
                "SELECT t.path,
                        json_extract(t.metadata, '$.title'),
                        json_extract(t.metadata, '$.artist'),
                        json_extract(t.metadata, '$.album'),
                        t.duration
                 FROM tracks_fts f
                 JOIN tracks t ON t.path = f.path
                 WHERE tracks_fts MATCH ?1
                 ORDER BY lower(json_extract(t.metadata, '$.title')), t.path
                 LIMIT ?2",
            )?;
            let pattern = format!("\"{}\"", query.replace('"', "\"\""));
            let rows = statement.query_map(params![pattern, limit], |row| {
                Ok(IndexedTrack {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    album: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    duration_seconds: row.get::<_, i64>(4).unwrap_or(0).max(0) as u64,
                    writable: row.get::<_, Option<i64>>(5).unwrap_or(Some(0)) != Some(0),
                    has_cover: row.get::<_, Option<i64>>(6).unwrap_or(Some(0)) != Some(0),
                })
            })?;
            let mut matches = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            // Filenames are not part of the trigram index, so file-name hits are
            // merged in with a LIKE pass to keep the old filter semantics.
            let like = format!("%{}%", query.to_lowercase());
            let mut statement = self.connection.prepare(
                "SELECT path,
                        json_extract(metadata, '$.title'),
                        json_extract(metadata, '$.artist'),
                        json_extract(metadata, '$.album'),
                        duration
                 FROM tracks
                 WHERE lower(path) LIKE ?1
                 ORDER BY lower(json_extract(metadata, '$.title')), path
                 LIMIT ?2",
            )?;
            let rows = statement.query_map(params![like, limit], |row| {
                Ok(IndexedTrack {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    album: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    duration_seconds: row.get::<_, i64>(4).unwrap_or(0).max(0) as u64,
                    writable: row.get::<_, Option<i64>>(5).unwrap_or(Some(0)) != Some(0),
                    has_cover: row.get::<_, Option<i64>>(6).unwrap_or(Some(0)) != Some(0),
                })
            })?;
            for row in rows.collect::<rusqlite::Result<Vec<_>>>()? {
                if !matches.iter().any(|item| item.path == row.path) {
                    matches.push(row);
                }
            }
            return Ok(matches);
        }
        let like = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut statement = self.connection.prepare(
            "SELECT path,
                    json_extract(metadata, '$.title'),
                    json_extract(metadata, '$.artist'),
                    json_extract(metadata, '$.album'),
                    duration
             FROM tracks
             WHERE path LIKE ?1 ESCAPE '\\'
                OR json_extract(metadata, '$.title') LIKE ?1 ESCAPE '\\'
                OR json_extract(metadata, '$.artist') LIKE ?1 ESCAPE '\\'
             ORDER BY lower(json_extract(metadata, '$.title')), path
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![like, limit], |row| {
            Ok(IndexedTrack {
                path: PathBuf::from(row.get::<_, String>(0)?),
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                album: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                duration_seconds: row.get::<_, i64>(4).unwrap_or(0).max(0) as u64,
                writable: false,
                has_cover: false,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    #[cfg(test)]
    pub(crate) fn fts_count(&self) -> i64 {
        self.connection
            .query_row("SELECT COUNT(*) FROM tracks_fts", [], |row| row.get(0))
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
    fn pages_follow_title_order_without_overlap() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        for (order, name) in ["Delta", "Alpha", "Charlie", "Bravo", "Echo"]
            .iter()
            .enumerate()
        {
            let path = PathBuf::from(format!("{name}.mp3"));
            index
                .store(&path, 10, order as u128, &track(&path, name))
                .unwrap();
        }
        let first = index.page(0, 2).unwrap();
        let second = index.page(2, 2).unwrap();
        let third = index.page(4, 2).unwrap();
        assert_eq!(
            first.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Bravo"]
        );
        assert_eq!(
            second.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Charlie", "Delta"]
        );
        assert_eq!(
            third.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Echo"]
        );
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn trigram_search_matches_cjk_substrings_and_short_queries_fall_back() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        for (order, name) in ["夜航·测试曲目 000", "夜航·测试曲目 001", "另一首歌"]
            .into_iter()
            .enumerate()
        {
            let path = PathBuf::from(format!("track-{order}.mp3"));
            index
                .store(&path, 10, order as u128, &track(&path, name))
                .unwrap();
        }
        let matches = index.search("测试曲目", 10).unwrap();
        assert_eq!(matches.len(), 2, "trigram should match the CJK substring");
        let short = index.search("夜航", 10).unwrap();
        assert_eq!(short.len(), 2, "two-character queries fall back to LIKE");
        assert!(index.search("不存在的歌", 10).unwrap().is_empty());
        let by_file = index.search("track-0", 10).unwrap();
        assert_eq!(by_file.len(), 1, "file-name hits stay searchable");
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn updating_or_pruning_a_track_keeps_the_search_index_in_sync() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let path = Path::new("a.mp3");
        index.store(path, 10, 1, &track(path, "旧标题")).unwrap();
        assert_eq!(index.fts_count(), 1);
        index.store(path, 20, 2, &track(path, "新标题")).unwrap();
        assert_eq!(index.fts_count(), 1, "an update replaces its FTS row");
        assert!(index.search("旧标题", 10).unwrap().is_empty());
        assert_eq!(index.search("新标题", 10).unwrap().len(), 1);
        index.prune(&HashSet::new()).unwrap();
        assert_eq!(index.fts_count(), 0, "pruning drops the FTS row too");
        assert_eq!(index.row_count(), 0);
        std::fs::remove_file(db).ok();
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
