use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static ENABLED: OnceLock<bool> = OnceLock::new();
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var("MUSICDESK_PROFILE")
            .ok()
            .map(|value| value.trim().to_ascii_lowercase())
            .is_some_and(|value| matches!(value.as_str(), "1" | "true" | "yes" | "on"))
    })
}

pub(crate) struct Span {
    category: &'static str,
    name: &'static str,
    started: Option<Instant>,
    detail: Option<String>,
}

pub(crate) fn span(category: &'static str, name: &'static str) -> Span {
    let active = enabled();
    Span {
        category,
        name,
        started: active.then(Instant::now),
        detail: None,
    }
}

pub(crate) fn span_with_detail(
    category: &'static str,
    name: &'static str,
    detail: impl FnOnce() -> String,
) -> Span {
    let mut span = span(category, name);
    if span.started.is_some() {
        span.detail = Some(detail());
    }
    span
}

#[cfg(test)]
impl Span {
    pub(crate) fn with_detail(mut self, detail: impl Into<String>) -> Self {
        if self.started.is_some() {
            self.detail = Some(detail.into());
        }
        self
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(started) = self.started else {
            return;
        };
        let ts_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = crate::settings::settings_path().with_file_name("musicdesk-profile.jsonl");
        let _ = write_event_to(
            &path,
            ts_ms,
            self.category,
            self.name,
            started.elapsed().as_secs_f64() * 1000.0,
            self.detail.as_deref(),
        );
    }
}

pub(crate) fn write_event_to(
    path: &Path,
    ts_ms: u128,
    category: &str,
    name: &str,
    elapsed_ms: f64,
    detail: Option<&str>,
) -> io::Result<()> {
    let mut event = serde_json::json!({
        "ts_ms": ts_ms,
        "category": category,
        "name": name,
        "elapsed_ms": elapsed_ms,
    });
    if let Some(detail) = detail {
        event["detail"] = serde_json::Value::String(detail.to_owned());
    }
    let mut line = serde_json::to_vec(&event).map_err(io::Error::other)?;
    line.push(b'\n');
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&line)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        thread,
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempFile(PathBuf);

    impl TempFile {
        fn new() -> Self {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!(
                "musicdesk-profile-{}-{id}.jsonl",
                std::process::id()
            )))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn writes_complete_jsonl_event() {
        let file = TempFile::new();
        super::write_event_to(&file.0, 123, "test", "event", 1.25, None).unwrap();
        let text = fs::read_to_string(&file.0).unwrap();
        let event: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(event["ts_ms"], 123);
        assert_eq!(event["category"], "test");
        assert_eq!(event["name"], "event");
        assert_eq!(event["elapsed_ms"], 1.25);
        assert!(event.get("detail").is_none());
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn escapes_detail_as_one_jsonl_line() {
        let file = TempFile::new();
        let detail = "quote \" slash \\ newline\n中文";
        super::write_event_to(&file.0, 1, "test", "escape", 0.5, Some(detail)).unwrap();
        let text = fs::read_to_string(&file.0).unwrap();
        assert_eq!(text.lines().count(), 1);
        let event: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(event["detail"], detail);
    }

    #[test]
    fn concurrent_writes_append_whole_events() {
        let file = TempFile::new();
        let threads = (0..8)
            .map(|thread_id| {
                let path = file.0.clone();
                thread::spawn(move || {
                    for index in 0..32 {
                        super::write_event_to(
                            &path,
                            index,
                            "parallel",
                            "write",
                            thread_id as f64,
                            Some(&format!("{thread_id}-{index}")),
                        )
                        .unwrap();
                    }
                })
            })
            .collect::<Vec<_>>();
        for thread in threads {
            thread.join().unwrap();
        }
        let text = fs::read_to_string(&file.0).unwrap();
        let events = text
            .lines()
            .map(serde_json::from_str::<serde_json::Value>)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(events.len(), 256);
    }

    #[test]
    fn disabled_span_does_not_create_a_profile_file() {
        let file = TempFile::new();
        let span = super::Span {
            category: "test",
            name: "disabled",
            started: None,
            detail: None,
        };
        drop(span.with_detail("ignored"));
        assert!(!file.0.exists());
    }
}
