//! Crash-safe replacement for small local state files.
//!
//! Settings, sidecar lyrics and AI history are rewritten in place. A direct
//! `fs::write` truncates the file first, so a crash, power loss or full disk
//! between truncate and the final byte leaves a half-written file behind.
//! `write_atomic` writes a temporary file in the same directory and renames it
//! over the target, so readers observe either the previous complete file or the
//! new complete file.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Replaces `path` with `bytes` using a same-directory temporary file + rename.
///
/// Parent directories are created on demand. On any failure the temporary file
/// is removed and the previous contents of `path` are left untouched.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(path);
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        // Flush the payload before the rename so a crash cannot expose an
        // empty or partial replacement.
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn temporary_path(path: &Path) -> PathBuf {
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("state");
    path.with_file_name(format!(
        ".{name}.{}.{nanos}.{sequence}.tmp",
        std::process::id()
    ))
}

#[cfg(test)]
mod tests {
    use super::write_atomic;
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    static FIXTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "musicdesk-atomic-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn entries(&self) -> Vec<String> {
            let mut names = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            names.sort();
            names
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn replaces_existing_file_without_leaving_a_temporary() {
        let fixture = Fixture::new();
        let target = fixture.path().join("settings.json");
        fs::write(&target, b"old").unwrap();

        write_atomic(&target, b"new").unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(fixture.entries(), vec!["settings.json".to_owned()]);
    }

    #[test]
    fn creates_missing_parent_directories() {
        let fixture = Fixture::new();
        let target = fixture.path().join("nested").join("settings.json");

        write_atomic(&target, b"payload").unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"payload");
    }

    #[test]
    fn failed_write_keeps_previous_contents_and_cleans_the_temporary() {
        let fixture = Fixture::new();
        let blocked = fixture.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();

        assert!(write_atomic(&blocked.join("settings.json"), b"new").is_err());
        assert_eq!(fs::read(&blocked).unwrap(), b"not a directory");
        assert_eq!(fixture.entries(), vec!["blocked".to_owned()]);
    }
}
