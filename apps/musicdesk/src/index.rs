//! Persistent library index backed by SQLite.
//!
//! The filesystem stays authoritative: every row is only a cache of the tags that
//! were read at a given (size, mtime). If the file changed, the row is ignored and
//! the scanner reads the file again. Deleting the database is always safe.

use crate::library::{LibraryTrack, TrackMetadata};
use crate::settings::LibrarySort;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const SCHEMA_VERSION: i64 = 6;

fn filter_param(filter: Option<&str>) -> String {
    filter.unwrap_or("").trim().to_lowercase()
}

fn fts_phrase(query: &str) -> String {
    format!("\"{}\"", query.replace('"', "\"\""))
}

fn order_clause(sort: LibrarySort, descending: bool, group_by_folder: bool) -> String {
    let key = match sort {
        LibrarySort::Filename => "name_lc",
        LibrarySort::Title => "title_key",
        LibrarySort::Artist => "artist_lc",
        LibrarySort::Album => "album_lc",
        LibrarySort::Duration => "duration",
        LibrarySort::ModifiedTime => "modified",
        LibrarySort::Format => "ext_lc",
    };
    let direction = if descending { "DESC" } else { "ASC" };
    if group_by_folder {
        format!("folder ASC, {key} {direction}, path ASC")
    } else {
        format!("{key} {direction}, path ASC")
    }
}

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

    pub(crate) fn search_summary(query: &str, limit: usize) -> Result<Vec<IndexedTrack>> {
        let path = crate::settings::settings_path().with_file_name("library-index.sqlite");
        Self::search_summary_at(&path, query, limit)
    }

    pub(crate) fn search_summary_at(
        path: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<IndexedTrack>> {
        if !path.try_exists()? {
            return Ok(Vec::new());
        }
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut statement = connection.prepare(
            "SELECT path, title, artist, album, duration FROM tracks
             WHERE ?1 = '' OR instr(title_key, ?1) > 0 OR instr(artist_lc, ?1) > 0
               OR instr(album_lc, ?1) > 0 OR instr(name_lc, ?1) > 0
             ORDER BY title_key, path LIMIT ?2",
        )?;
        let rows = statement.query_map(
            params![filter_param(Some(query)), limit.min(50) as i64],
            |row| {
                Ok(IndexedTrack {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    title: row.get(1)?,
                    artist: row.get(2)?,
                    album: row.get(3)?,
                    duration_seconds: row.get::<_, i64>(4)?.max(0) as u64,
                    writable: false,
                    has_cover: false,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn migrate(&self) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        let version: i64 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version >= SCHEMA_VERSION {
            transaction.commit()?;
            return Ok(());
        }
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS tracks (
                path TEXT PRIMARY KEY,
                size INTEGER NOT NULL,
                modified INTEGER NOT NULL,
                metadata TEXT NOT NULL,
                duration INTEGER NOT NULL,
                writable INTEGER NOT NULL
            );",
        )?;
        if version < 3 {
            // Persist the lowercase sort keys and folder so ORDER BY can use
            // indexes instead of evaluating json_extract for every row.
            let name = r"replace(path, rtrim(path, replace(replace(path, '\', ''), '/', '')), '')";
            let ext = format!(
                "CASE WHEN instr({name}, '.') = 0 THEN '' \
                 ELSE substr({name}, length(rtrim({name}, replace({name}, '.', ''))) + 1) END"
            );
            let folder = format!(
                "CASE WHEN length({name}) = length(path) THEN '' \
                 ELSE rtrim(substr(path, 1, length(path) - length({name})), '\\' || '/') END"
            );
            transaction.execute_batch(&format!(
                "ALTER TABLE tracks ADD COLUMN title TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN artist TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN album TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN title_lc TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN artist_lc TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN album_lc TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN name_lc TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN ext_lc TEXT NOT NULL DEFAULT '';
                 ALTER TABLE tracks ADD COLUMN folder TEXT NOT NULL DEFAULT '';
                 UPDATE tracks SET
                    title = coalesce(json_extract(metadata, '$.title'), ''),
                    artist = coalesce(json_extract(metadata, '$.artist'), ''),
                    album = coalesce(json_extract(metadata, '$.album'), '');
                 UPDATE tracks SET
                    title_lc = lower(title),
                    artist_lc = lower(artist),
                    album_lc = lower(album),
                    name_lc = lower({name}),
                    ext_lc = lower({ext}),
                    folder = {folder};
                 CREATE INDEX IF NOT EXISTS tracks_title ON tracks(title_lc, path);
                 CREATE INDEX IF NOT EXISTS tracks_artist ON tracks(artist_lc, path);
                 CREATE INDEX IF NOT EXISTS tracks_album ON tracks(album_lc, path);
                 CREATE INDEX IF NOT EXISTS tracks_duration ON tracks(duration, path);
                 CREATE INDEX IF NOT EXISTS tracks_modified ON tracks(modified, path);
                 CREATE INDEX IF NOT EXISTS tracks_name ON tracks(name_lc, path);
                 CREATE INDEX IF NOT EXISTS tracks_ext ON tracks(ext_lc, path);
                 CREATE INDEX IF NOT EXISTS tracks_folder ON tracks(folder, title_lc, path);"
            ))?;
        }
        if version < 5 {
            // `title_key` is the effective sort title (file stem when the tag is
            // empty). Persisting it lets ORDER BY use an index instead of a CASE
            // expression over every row.
            transaction.execute_batch(
                "ALTER TABLE tracks ADD COLUMN title_key TEXT NOT NULL DEFAULT '';
                 UPDATE tracks SET title_key =
                    CASE WHEN title = '' THEN name_lc ELSE title_lc END;
                 CREATE INDEX IF NOT EXISTS tracks_title_key ON tracks(title_key, path);
                 CREATE INDEX IF NOT EXISTS tracks_folder_title
                    ON tracks(folder, title_key, path);",
            )?;
        }
        // v5 excluded paths from the tokenizer. Rebuild once from tracks, even
        // for older indexes whose FTS rowids were independent of tracks.rowid.
        // Triggers keep each write atomic, including inside a scanner batch.
        transaction.execute_batch(
            "DROP TRIGGER IF EXISTS tracks_fts_insert;
             DROP TRIGGER IF EXISTS tracks_fts_update;
             DROP TRIGGER IF EXISTS tracks_fts_delete;
             DROP TABLE IF EXISTS tracks_fts;
             CREATE VIRTUAL TABLE tracks_fts USING fts5(
                path, title, artist, album, tokenize = 'trigram'
             );
             INSERT INTO tracks_fts (rowid, path, title, artist, album)
                SELECT rowid, path, title, artist, album FROM tracks;
             CREATE TRIGGER tracks_fts_insert AFTER INSERT ON tracks BEGIN
                INSERT INTO tracks_fts (rowid, path, title, artist, album)
                VALUES (new.rowid, new.path, new.title, new.artist, new.album);
             END;
             CREATE TRIGGER tracks_fts_update AFTER UPDATE ON tracks BEGIN
                DELETE FROM tracks_fts WHERE rowid = old.rowid;
                INSERT INTO tracks_fts (rowid, path, title, artist, album)
                VALUES (new.rowid, new.path, new.title, new.artist, new.album);
             END;
             CREATE TRIGGER tracks_fts_delete AFTER DELETE ON tracks BEGIN
                DELETE FROM tracks_fts WHERE rowid = old.rowid;
             END;",
        )?;
        transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        transaction.commit()?;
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
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = path
            .extension()
            .map(|value| value.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let folder = path
            .parent()
            .map(|value| value.display().to_string())
            .unwrap_or_default();
        let title = track.metadata.title.clone();
        let artist = track.metadata.artist.clone();
        let album = track.metadata.album.clone();
        let title_key = if title.is_empty() {
            name.to_lowercase()
        } else {
            title.to_lowercase()
        };
        self.connection.execute(
            "INSERT INTO tracks (
                path, size, modified, metadata, duration, writable,
                title, artist, album, title_lc, artist_lc, album_lc, name_lc, ext_lc, folder,
                title_key
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, lower(?7), lower(?8), lower(?9),
                       lower(?10), ?11, ?12, lower(?13))
             ON CONFLICT(path) DO UPDATE SET
                size = excluded.size,
                modified = excluded.modified,
                metadata = excluded.metadata,
                duration = excluded.duration,
                writable = excluded.writable,
                title = excluded.title,
                artist = excluded.artist,
                album = excluded.album,
                title_lc = excluded.title_lc,
                artist_lc = excluded.artist_lc,
                album_lc = excluded.album_lc,
                name_lc = excluded.name_lc,
                ext_lc = excluded.ext_lc,
                folder = excluded.folder,
                title_key = excluded.title_key",
            params![
                path.to_string_lossy().as_ref(),
                size as i64,
                modified as i64,
                metadata,
                track.duration_seconds as i64,
                i64::from(track.writable),
                title,
                artist,
                album,
                name,
                extension,
                folder,
                title_key,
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
        let transaction = self.connection.unchecked_transaction()?;
        for path in &stale {
            let path_key = path.to_string_lossy();
            transaction.execute(
                "DELETE FROM tracks WHERE path = ?1",
                params![path_key.as_ref()],
            )?;
        }
        transaction.commit()?;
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

impl IndexedTrack {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            path: PathBuf::from(row.get::<_, String>(0)?),
            title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            artist: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            album: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            duration_seconds: row.get::<_, i64>(4).unwrap_or(0).max(0) as u64,
            writable: row.get::<_, i64>(5).unwrap_or(0) != 0,
            has_cover: row.get::<_, i64>(6).unwrap_or(0) != 0,
        })
    }
}

impl LibraryIndex {
    /// One page of tracks ordered by title (then path), for list virtualization.
    ///
    /// Used by the startup hydration: the first page fills the library while the
    /// real scan runs, and a failed scan falls back to these cached rows.
    pub(crate) fn page(&self, offset: usize, limit: usize) -> Result<Vec<IndexedTrack>> {
        let mut statement = self.connection.prepare(
            "SELECT path, title, artist, album, duration, writable,
                    coalesce(json_extract(metadata, '$.has_cover'), 0)
             FROM tracks
             ORDER BY title_lc, path
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement.query_map(
            params![limit.max(1) as i64, offset as i64],
            IndexedTrack::from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // Only internal projections and sort clauses are interpolated. Keep MATCH
    // on the outer side of the join so sorting cannot drive a scan of tracks.
    fn query_tracks<T>(
        &self,
        columns: &str,
        filter: Option<&str>,
        order: &str,
        limit: usize,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let filter = filter.unwrap_or_default().trim();
        let (source, term) = if filter.is_empty() {
            ("tracks", None)
        } else if filter.chars().nth(2).is_some() {
            (
                "(SELECT rowid AS track_id FROM tracks_fts WHERE tracks_fts MATCH ?1) AS hits
                 CROSS JOIN tracks ON tracks.rowid = hits.track_id",
                Some(fts_phrase(filter)),
            )
        } else {
            (
                "tracks WHERE instr(lower(path), ?1) > 0
                    OR instr(title_lc, ?1) > 0
                    OR instr(artist_lc, ?1) > 0
                    OR instr(album_lc, ?1) > 0",
                Some(filter.to_lowercase()),
            )
        };
        let sql = format!("SELECT {columns} FROM {source} ORDER BY {order} LIMIT ?");
        let mut statement = self.connection.prepare(&sql)?;
        let limit = limit.clamp(1, 1_000_000) as i64;
        let rows = match term {
            Some(term) => statement.query_map(params![term, limit], map)?,
            None => statement.query_map(params![limit], map)?,
        };
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Full rows for tests and benchmarks, using the same filter as the list.
    #[cfg(test)]
    fn matching_tracks(
        &self,
        filter: Option<&str>,
        order: &str,
        limit: usize,
    ) -> Result<Vec<IndexedTrack>> {
        self.query_tracks(
            "path, title, artist, album, duration, writable,
             coalesce(json_extract(metadata, '$.has_cover'), 0)",
            filter,
            order,
            limit,
            IndexedTrack::from_row,
        )
    }

    #[cfg(test)]
    pub(crate) fn search(&self, query: &str, limit: usize) -> Result<Vec<IndexedTrack>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.matching_tracks(Some(query), "title_lc, path", limit.min(5000))
    }

    /// Lightweight, ordered and filtered rows for the whole visible library.
    ///
    /// Mirrors [`crate::library::sort_indices`] while sorting on the persisted
    /// lowercase columns (`title_key`, `name_lc`, ...) so the indexes can serve
    /// ORDER BY instead of re-evaluating json_extract for every row.
    #[cfg(test)]
    pub(crate) fn query_paths(
        &self,
        filter: Option<&str>,
        sort: LibrarySort,
        descending: bool,
        group_by_folder: bool,
        limit: usize,
    ) -> Result<Vec<IndexedTrack>> {
        let order = order_clause(sort, descending, group_by_folder);
        self.matching_tracks(filter, &order, limit)
    }

    /// Paths only: what the list needs for a large library, without allocating
    /// three strings per row.
    pub(crate) fn query_path_list(
        &self,
        filter: Option<&str>,
        sort: LibrarySort,
        descending: bool,
        group_by_folder: bool,
        limit: usize,
    ) -> Result<Vec<PathBuf>> {
        let order = order_clause(sort, descending, group_by_folder);
        self.query_tracks("path", filter, &order, limit, |row| {
            row.get::<_, String>(0).map(PathBuf::from)
        })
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

/// Restores a cached summary by stat-ing the file first (blocking I/O).
///
/// Called from background page loaders: the fingerprint makes sure an
/// externally edited file is re-read instead of serving stale tags.
pub(crate) fn cached_track_for(
    index: Option<&SharedIndex>,
    path: &Path,
    modified_time: u64,
    created_time: u64,
) -> Option<LibraryTrack> {
    let info = std::fs::metadata(path).ok()?;
    let modified = info
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    cached_track(
        index,
        path,
        info.len(),
        modified,
        modified_time,
        created_time,
    )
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
    fn read_only_summary_searches_titles_artists_albums_and_filenames() {
        let directory = std::env::temp_dir().join(format!(
            "musicdesk-index-summary-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let database = directory.join("library.sqlite");
        assert!(
            LibraryIndex::search_summary_at(&database, "", 1)
                .unwrap()
                .is_empty()
        );
        assert!(!database.exists());
        let index = LibraryIndex::open(&database).unwrap();
        let path = directory.join("晚安.flac");
        let mut indexed = track(&path, "Titre");
        indexed.metadata.artist = "Elodie".into();
        indexed.metadata.album = "Album".into();
        index.store(&path, 0, 0, &indexed).unwrap();
        for query in ["TITRE", "elodie", "ALBUM", "晚安"] {
            let matches = LibraryIndex::search_summary_at(&database, query, 1).unwrap();
            assert_eq!(matches[0].path, path);
        }
        assert!(
            LibraryIndex::search_summary_at(&database, "missing", 50)
                .unwrap()
                .is_empty()
        );
        assert!(
            LibraryIndex::search_summary_at(&database, "", 0)
                .unwrap()
                .is_empty()
        );
        drop(index);
        std::fs::remove_dir_all(directory).unwrap();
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
        assert_eq!(short.len(), 2, "two-character queries use literal matching");
        assert!(index.search("不存在的歌", 10).unwrap().is_empty());
        let by_file = index.search("track-0", 10).unwrap();
        assert_eq!(by_file.len(), 1, "file-name hits stay searchable");
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn path_list_filter_uses_fts_for_long_queries_and_keeps_filename_hits() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let first = PathBuf::from("D:/Music/Artist/夜航-001.mp3");
        let second = PathBuf::from("D:/Music/Artist/另一首歌.mp3");
        index
            .store(&first, 10, 1, &track(&first, "夜航·测试曲目"))
            .unwrap();
        index
            .store(&second, 10, 2, &track(&second, "另一首歌"))
            .unwrap();

        let title_hits = index
            .query_path_list(Some("测试曲目"), LibrarySort::Title, false, false, 10)
            .unwrap();
        assert_eq!(title_hits, vec![first.clone()]);

        let filename_hits = index
            .query_path_list(Some("夜航-001"), LibrarySort::Filename, false, false, 10)
            .unwrap();
        assert_eq!(filename_hits, vec![first.clone()]);

        let short_hits = index
            .query_path_list(Some("夜航"), LibrarySort::Filename, false, false, 10)
            .unwrap();
        assert_eq!(short_hits, vec![first]);
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn path_filters_treat_wildcards_and_quotes_as_literals() {
        let index = LibraryIndex {
            connection: Connection::open_in_memory().unwrap(),
        };
        index.migrate().unwrap();
        let literal = Path::new(r#"D:\音乐收藏\Mix%Hits\A_B\say"hi.flac"#);
        let other = Path::new(r"D:\音乐收藏\MixMoreHits\AxB\sayhi.flac");
        for path in [literal, other] {
            index.store(path, 1, 1, &track(path, "Title")).unwrap();
        }
        for query in ["mix%hits", "A_B", "say\"hi", r"Hits\A_B", "%", "_", "\""] {
            let paths = index
                .query_path_list(Some(query), LibrarySort::Filename, false, false, 10)
                .unwrap();
            assert_eq!(paths, [literal.to_owned()], "{query:?}");
            let matches = index.search(query, 10).unwrap();
            assert_eq!(matches.len(), 1, "{query:?}");
            assert_eq!(matches[0].path, literal);
        }
        assert!(index.search("hi\" OR \"Mix", 10).unwrap().is_empty());
    }

    #[test]
    fn path_and_tag_hits_share_one_grouped_order_and_limit() {
        let index = LibraryIndex {
            connection: Connection::open_in_memory().unwrap(),
        };
        index.migrate().unwrap();
        for (path, title) in [
            ("B/other.flac", "Zulu 夜航曲"),
            ("A/夜航曲-1.flac", "Alpha"),
            ("A/夜航曲-2.flac", "Beta 夜航曲"),
        ] {
            let path = Path::new(path);
            index.store(path, 1, 1, &track(path, title)).unwrap();
        }
        let paths = index
            .query_path_list(Some(" 夜航曲 "), LibrarySort::Title, true, true, 2)
            .unwrap();
        assert_eq!(
            paths,
            [
                PathBuf::from("A/夜航曲-2.flac"),
                PathBuf::from("A/夜航曲-1.flac")
            ]
        );
        assert_eq!(index.search("夜航曲", 2).unwrap().len(), 2);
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
    /// Manual 100k-track benchmark: `cargo test -p musicdesk --locked large_library_query_benchmark -- --ignored --nocapture`
    #[test]
    #[ignore = "manual large-library benchmark"]
    fn large_library_query_benchmark() {
        use crate::settings::LibrarySort;
        use std::time::Instant;
        let total = 100_000usize;
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        index
            .connection
            .execute_batch("BEGIN;")
            .expect("begin transaction");
        for number in 0..total {
            let path = PathBuf::from(format!(
                "D:/Music/Library/Artist {:02}/Album {:02}/track-{number:05}.mp3",
                number % 40,
                number % 200
            ));
            let title = format!("夜航·测试曲目 {number:05}");
            let track = LibraryTrack {
                path: path.clone(),
                metadata: crate::library::TrackMetadata {
                    title,
                    artist: format!("Artist {:02}", number % 40),
                    album: format!("Album {:02}", number % 200),
                    has_cover: number % 3 == 0,
                    ..Default::default()
                },
                duration_seconds: 180 + (number % 120) as u64,
                writable: true,
                modified_time: 0,
                created_time: 0,
            };
            index
                .store(&path, number as u64, number as u128, &track)
                .expect("insert benchmark row");
        }
        index.connection.execute_batch("COMMIT;").expect("commit");

        let started = Instant::now();
        let all = index
            .query_paths(None, LibrarySort::Title, false, false, total + 10)
            .unwrap();
        let list = started.elapsed();
        assert_eq!(all.len(), total);

        let started = Instant::now();
        let path_list = index
            .query_path_list(None, LibrarySort::Title, false, false, total + 10)
            .unwrap();
        let paths_only = started.elapsed();
        assert_eq!(path_list.len(), total);

        let started = Instant::now();
        let filtered = index
            .query_paths(
                Some("测试曲目 099"),
                LibrarySort::Title,
                false,
                false,
                total,
            )
            .unwrap();
        let substring = started.elapsed();

        let started = Instant::now();
        let fts = index.search("测试曲目", total).unwrap();
        let trigram = started.elapsed();

        let started = Instant::now();
        let name_filtered = index
            .query_paths(
                Some("track-099"),
                LibrarySort::Filename,
                false,
                false,
                total,
            )
            .unwrap();
        let by_name = started.elapsed();

        let started = Instant::now();
        let first_page = index.page(0, 200).unwrap();
        let page = started.elapsed();

        let started = Instant::now();
        let mut cached_hits = 0;
        for number in 0..200 {
            let path = PathBuf::from(format!(
                "D:/Music/Library/Artist {:02}/Album {:02}/track-{number:05}.mp3",
                number % 40,
                number % 200
            ));
            if index.cached(&path, number as u64, number as u128).is_some() {
                cached_hits += 1;
            }
        }
        let cached = started.elapsed();

        println!(
            "rows={total} list={:?} path_list={:?} substring_filter={:?} ({}) trigram_filter={:?} ({}) \
             filename_filter={:?} ({}) page={:?} ({}) cached_200={:?} ({cached_hits})",
            list,
            paths_only,
            substring,
            filtered.len(),
            trigram,
            fts.len(),
            by_name,
            name_filtered.len(),
            page,
            first_page.len(),
            cached
        );
        std::fs::remove_file(db).ok();
    }
    #[test]
    fn upgrades_a_version_two_database_without_losing_rows() {
        let db = temp_db().with_extension("musicdesk-migrate.sqlite");
        {
            let connection = Connection::open(&db).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE tracks (
                        path TEXT PRIMARY KEY,
                        size INTEGER NOT NULL,
                        modified INTEGER NOT NULL,
                        metadata TEXT NOT NULL,
                        duration INTEGER NOT NULL,
                        writable INTEGER NOT NULL
                     );
                     CREATE VIRTUAL TABLE tracks_fts USING fts5(
                        path UNINDEXED, title, artist, album, tokenize = 'trigram'
                     );
                     INSERT INTO tracks VALUES (
                        'C:/Music/a.mp3', 1, 2,
                        '{\"title\":\"Old Title\",\"artist\":\"Someone\",\"album\":\"Album\"}', 100, 1
                     );
                     INSERT INTO tracks_fts (path, title, artist, album)
                        VALUES ('C:/Music/a.mp3', 'Old Title', 'Someone', 'Album');
                     PRAGMA user_version = 2;",
                )
                .unwrap();
        }
        let index = LibraryIndex::open(&db).unwrap();
        assert_eq!(index.row_count(), 1, "the migration keeps existing rows");
        let paths = index
            .query_path_list(None, LibrarySort::Title, false, false, 10)
            .unwrap();
        assert_eq!(paths, vec![PathBuf::from("C:/Music/a.mp3")]);
        assert_eq!(index.search("Old Title", 10).unwrap().len(), 1);
        assert!(
            index
                .query_path_list(Some("someone"), LibrarySort::Title, false, false, 10)
                .unwrap()
                .len()
                == 1
        );
        std::fs::remove_file(db).ok();
    }
    #[test]
    fn upgrades_v5_paths_and_tags_without_renumbering_tracks() {
        let db = temp_db().with_extension("v5.sqlite");
        let path = Path::new("D:/往日收藏/旧文件.flac");
        {
            let connection = Connection::open(&db).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE tracks (
                    path TEXT PRIMARY KEY, size INTEGER NOT NULL, modified INTEGER NOT NULL,
                    metadata TEXT NOT NULL, duration INTEGER NOT NULL, writable INTEGER NOT NULL,
                    title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
                    title_lc TEXT NOT NULL, artist_lc TEXT NOT NULL, album_lc TEXT NOT NULL,
                    name_lc TEXT NOT NULL, ext_lc TEXT NOT NULL, folder TEXT NOT NULL,
                    title_key TEXT NOT NULL
                 );
                 CREATE VIRTUAL TABLE tracks_fts USING fts5(
                    path UNINDEXED, title, artist, album, tokenize = 'trigram'
                 );
                 PRAGMA user_version = 5;",
                )
                .unwrap();
            let metadata = CachedMetadata::from_metadata(&track(path, "旧标题").metadata);
            connection.execute(
                "INSERT INTO tracks (rowid, path, size, modified, metadata, duration, writable,
                    title, artist, album, title_lc, artist_lc, album_lc, name_lc, ext_lc, folder, title_key)
                 VALUES (41, ?1, 17, 23, ?2, 213, 1, '旧标题', 'Artist', '', '旧标题', 'artist',
                         '', '旧文件.flac', 'flac', 'D:/往日收藏', '旧标题')",
                params![path.to_string_lossy().as_ref(), serde_json::to_string(&metadata).unwrap()],
            ).unwrap();
            connection
                .execute_batch(
                    "INSERT INTO tracks_fts (rowid, path, title, artist, album)
                 SELECT rowid, path, title, artist, album FROM tracks;",
                )
                .unwrap();
        }
        {
            let index = LibraryIndex::open(&db).unwrap();
            let version: i64 = index
                .connection
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, SCHEMA_VERSION);
            assert_eq!(index.row_count(), 1);
            assert_eq!(index.fts_count(), 1);
            assert_eq!(index.cached(path, 17, 23).unwrap().metadata.title, "旧标题");
            let rowid: i64 = index
                .connection
                .query_row(
                    "SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?1",
                    [fts_phrase("往日收藏")],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(rowid, 41);
            for query in ["往日收藏", "旧文件", "旧标题", "ARTIST"] {
                let hits = index
                    .query_path_list(Some(query), LibrarySort::Title, false, false, 10)
                    .unwrap();
                assert_eq!(hits, [path.to_owned()], "{query:?}");
            }
            index.store(path, 18, 24, &track(path, "新标题")).unwrap();
        }
        let index = LibraryIndex::open(&db).unwrap();
        assert!(index.search("旧标题", 10).unwrap().is_empty());
        assert_eq!(index.search("新标题", 10).unwrap().len(), 1);
        assert_eq!(index.search("往日收藏", 10).unwrap().len(), 1);
        assert_eq!(index.prune(&HashSet::new()).unwrap(), 1);
        assert_eq!(index.fts_count(), 0);
        drop(index);
        std::fs::remove_file(db).unwrap();
    }

    #[test]
    fn failed_fts_backfill_rolls_back_schema_and_version() {
        let index = LibraryIndex {
            connection: Connection::open_in_memory().unwrap(),
        };
        // A damaged v5 table lacks album, so the backfill fails after DROP TABLE.
        index
            .connection
            .execute_batch(
                "CREATE TABLE tracks (path TEXT PRIMARY KEY, title TEXT, artist TEXT);
             INSERT INTO tracks VALUES ('old.flac', 'Original', 'Artist');
             CREATE VIRTUAL TABLE tracks_fts USING fts5(
                path UNINDEXED, title, artist, album, tokenize = 'trigram'
             );
             INSERT INTO tracks_fts VALUES ('old.flac', 'Original', 'Artist', '');
             PRAGMA user_version = 5;",
            )
            .unwrap();
        assert!(index.migrate().is_err());
        let version: i64 = index
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 5);
        assert_eq!(index.row_count(), 1);
        assert_eq!(index.fts_count(), 1);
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
    fn query_paths_matches_in_memory_sort_modes() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let rows = [
            ("a.mp3", "Beta", "Zed", "Second", 300, 3),
            ("b.flac", "alpha", "Amy", "First", 90, 1),
            ("c.ogg", "", "Mike", "", 200, 2),
            ("d.m4a", "Delta", "", "Third", 120, 4),
        ];
        let mut tracks = Vec::new();
        for (path, title, artist, album, duration, modified) in rows {
            let path = PathBuf::from(path);
            let track = LibraryTrack {
                path: path.clone(),
                metadata: TrackMetadata {
                    title: title.into(),
                    artist: artist.into(),
                    album: album.into(),
                    ..Default::default()
                },
                duration_seconds: duration,
                writable: true,
                modified_time: modified,
                created_time: 0,
            };
            index.store(&path, 10, modified as u128, &track).unwrap();
            tracks.push(track);
        }
        for sort in [
            LibrarySort::Filename,
            LibrarySort::Title,
            LibrarySort::Artist,
            LibrarySort::Album,
            LibrarySort::Duration,
            LibrarySort::ModifiedTime,
            LibrarySort::Format,
        ] {
            for descending in [false, true] {
                let mut expected: Vec<usize> = (0..tracks.len()).collect();
                crate::library::sort_indices(&tracks, &mut expected, sort, descending);
                let expected_paths: Vec<_> = expected
                    .into_iter()
                    .map(|i| tracks[i].path.clone())
                    .collect();
                let actual: Vec<_> = index
                    .query_paths(None, sort, descending, false, 100)
                    .unwrap()
                    .into_iter()
                    .map(|row| row.path)
                    .collect();
                assert_eq!(actual, expected_paths, "{sort:?} descending={descending}");
            }
        }
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn query_paths_filters_title_artist_album_and_file_name() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        for (order, (name, artist)) in [("测试曲目", "远山与风"), ("另一首歌", "Someone")]
            .into_iter()
            .enumerate()
        {
            let path = PathBuf::from(format!("folder/track-{order}.mp3"));
            let track = LibraryTrack {
                path: path.clone(),
                metadata: TrackMetadata {
                    title: name.into(),
                    artist: artist.into(),
                    ..Default::default()
                },
                duration_seconds: 0,
                writable: true,
                modified_time: 0,
                created_time: 0,
            };
            index.store(&path, 1, order as u128, &track).unwrap();
        }
        let titles =
            |rows: Vec<IndexedTrack>| rows.into_iter().map(|row| row.title).collect::<Vec<_>>();
        assert_eq!(
            titles(
                index
                    .query_paths(Some("测试"), LibrarySort::Filename, false, false, 100)
                    .unwrap()
            ),
            ["测试曲目"]
        );
        assert_eq!(
            titles(
                index
                    .query_paths(Some("someone"), LibrarySort::Filename, false, false, 100)
                    .unwrap()
            ),
            ["另一首歌"],
            "artist matching is case-insensitive for ASCII"
        );
        assert_eq!(
            titles(
                index
                    .query_paths(Some("track-1"), LibrarySort::Filename, false, false, 100)
                    .unwrap()
            ),
            ["另一首歌"],
            "file-name hits stay searchable"
        );
        assert!(
            index
                .query_paths(Some("missing"), LibrarySort::Filename, false, false, 100)
                .unwrap()
                .is_empty()
        );
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn query_paths_groups_folders_before_the_sort_key() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        for (order, path, title, artist) in [
            (0, r"C:\Music\Album B\b.mp3", "Beta", "B"),
            (1, r"C:\Music\Album A\z.mp3", "Zulu", "A"),
            (2, r"C:\Music\Album B\a.mp3", "Alpha", "B"),
        ] {
            let path = PathBuf::from(path);
            let track = LibraryTrack {
                path: path.clone(),
                metadata: TrackMetadata {
                    title: title.into(),
                    artist: artist.into(),
                    ..Default::default()
                },
                duration_seconds: 0,
                writable: true,
                modified_time: 0,
                created_time: 0,
            };
            index.store(&path, 1, order as u128, &track).unwrap();
        }
        let grouped: Vec<_> = index
            .query_paths(None, LibrarySort::Title, false, true, 100)
            .unwrap()
            .into_iter()
            .map(|row| row.title)
            .collect();
        assert_eq!(
            grouped,
            ["Zulu", "Alpha", "Beta"],
            "folders sort first, then the title sort applies inside each folder"
        );
        std::fs::remove_file(db).ok();
    }

    #[test]
    fn query_paths_honours_the_limit() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        for order in 0..5 {
            let path = PathBuf::from(format!("{order}.mp3"));
            index.store(&path, 1, order, &track(&path, "Same")).unwrap();
        }
        assert_eq!(
            index
                .query_paths(None, LibrarySort::Filename, false, false, 2)
                .unwrap()
                .len(),
            2
        );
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

    #[test]
    fn page_reads_persisted_writable_and_cover_flags() {
        let db = temp_db().with_extension("sqlite");
        let index = LibraryIndex::open(&db).unwrap();
        let mut t = track(Path::new("cover.flac"), "With Cover");
        t.writable = true;
        t.metadata.cover = Some(std::sync::Arc::new(vec![1, 2, 3]));
        index.store(Path::new("cover.flac"), 12, 34, &t).unwrap();
        let page = index.page(0, 10).unwrap();
        assert_eq!(page.len(), 1);
        assert!(page[0].writable);
        assert!(page[0].has_cover);
        std::fs::remove_file(db).ok();
    }
}
