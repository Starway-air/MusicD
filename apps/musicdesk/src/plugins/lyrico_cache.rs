//! A worker lives for one call. Carry bounded, in-memory Lyrico cache entries
//! across calls without writing session data into plugin manifests or settings.
use super::{Kind, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

const MAX_KEYS: usize = 64;
const MAX_BYTES: usize = 128 * 1024;
const MAX_SCOPES: usize = 32;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    value: String,
    expires: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct State(BTreeMap<String, Entry>);

impl State {
    fn prune(&mut self, now: u64) {
        self.0.retain(|_, e| e.expires == 0 || e.expires > now);
    }

    fn trim(&mut self) {
        let mut bytes = self
            .0
            .iter()
            .map(|(k, v)| k.len() + v.value.len())
            .sum::<usize>();
        while self.0.len() > MAX_KEYS || bytes > MAX_BYTES {
            // Keep entries with no expiry; evict the soonest expiry first.
            let Some(key) = self
                .0
                .iter()
                .min_by_key(|(_, v)| if v.expires == 0 { u64::MAX } else { v.expires })
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(old) = self.0.remove(&key) {
                bytes -= key.len() + old.value.len()
            }
        }
    }

    pub(super) fn call(&mut self, args: &[Value], now: u64) -> Value {
        self.prune(now);
        let key = args.get(1).and_then(Value::as_str).unwrap_or("");
        match args.first().and_then(Value::as_str) {
            Some("get") => {
                if let Some(e) = self.0.get(key) {
                    return Value::String(e.value.clone());
                }
            }
            Some("set") => {
                let value = args.get(2).and_then(Value::as_str).unwrap_or("");
                if key.len() + value.len() <= MAX_BYTES {
                    let ttl = args.get(3).and_then(Value::as_u64).unwrap_or(0);
                    self.0.insert(
                        key.to_owned(),
                        Entry {
                            value: value.to_owned(),
                            expires: if ttl == 0 { 0 } else { now.saturating_add(ttl) },
                        },
                    );
                    self.trim();
                }
            }
            Some("remove") => {
                self.0.remove(key);
            }
            Some("clear") => self.0.clear(),
            _ => {}
        }
        Value::String(String::new())
    }
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Default)]
struct Store(BTreeMap<[u8; 32], (u64, State)>);
static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

pub(super) struct Session {
    scope: [u8; 32],
    original: State,
}

impl Session {
    pub(super) fn start(request: &Request) -> Option<Self> {
        let p = &request.plugin;
        if p.kind != Kind::Lyrico || matches!(request.method.as_str(), "syntax" | "inspect") {
            return None;
        }
        let mut hash = Sha256::new();
        hash.update(
            serde_json::to_vec(&(
                &p.id,
                &p.package_id,
                &p.version,
                p.updated_at,
                &p.subscription,
                &request.argument["config"],
            ))
            .ok()?,
        );
        hash.update(p.script.as_bytes());
        let scope = hash.finalize().into();
        let mut store = STORE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let original = store
            .0
            .get_mut(&scope)
            .map(|(used, state)| {
                *used = now;
                state.prune(now);
                state.clone()
            })
            .unwrap_or_default();
        Some(Self { scope, original })
    }

    pub(super) fn snapshot(&self) -> State {
        self.original.clone()
    }

    pub(super) fn finish(self, mut after: State) {
        if self.original.0 == after.0 {
            return;
        }
        let now = now_ms();
        after.prune(now);
        let mut store = STORE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if store.0.len() >= MAX_SCOPES
            && !store.0.contains_key(&self.scope)
            && let Some(key) = store
                .0
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| *key)
        {
            store.0.remove(&key);
        }
        let (used, live) = store.0.entry(self.scope).or_default();
        *used = now;
        live.prune(now);
        // A concurrent search may have changed other keys while this worker ran.
        // Merge only the keys that differ from this call's initial snapshot.
        for (key, value) in &self.original.0 {
            if !after.0.contains_key(key) && live.0.get(key) == Some(value) {
                live.0.remove(key);
            }
        }
        for (key, value) in after.0 {
            if self.original.0.get(&key) != Some(&value) {
                live.0.insert(key, value);
            }
        }
        live.trim();
    }
}

#[cfg(test)]
mod tests {
    use super::{Session, State};
    use crate::plugins::{Kind, Request, engine::tests::fixture};
    use serde_json::json;

    #[test]
    fn lyrico_callbacks_share_only_successful_cache_writes_in_the_same_scope() {
        let plugin = fixture(
            r#"
            function searchSongs({keyword}) {
                if (keyword === 'fail') {
                    Platform.cache.clear();
                    throw new Error('failed after clear');
                }
                if (keyword === 'store') {
                    Platform.cache.set('item', 'ok');
                    Platform.cache.set('extra', 'second', 60000);
                }
                if (keyword === 'remove') Platform.cache.remove('item');
                if (keyword === 'reset') Platform.cache.clear();
                return [Platform.cache.get('item'), Platform.cache.get('extra')];
            }
        "#,
            Kind::Lyrico,
        );
        let call = |keyword: &str, realm: &str| {
            crate::plugins::invoke_sync(
                plugin.clone(),
                "searchSongs",
                json!({"keyword":keyword,"config":{"realm":realm}}),
            )
        };
        assert_eq!(call("store", "a").unwrap(), json!(["ok", "second"]));
        assert!(call("fail", "a").is_err());
        assert_eq!(call("read", "b").unwrap(), json!(["", ""]));
        assert_eq!(call("read", "a").unwrap(), json!(["ok", "second"]));
        assert_eq!(call("remove", "a").unwrap(), json!(["", "second"]));
        assert_eq!(call("reset", "a").unwrap(), json!(["", ""]));
        assert_eq!(call("read", "a").unwrap(), json!(["", ""]));
    }

    #[test]
    fn lyrico_cache_limits_entries_expires_and_merges_parallel_updates() {
        let mut state = State::default();
        state.call(&[json!("set"), json!("k"), json!("v"), json!(10)], 10);
        assert_eq!(state.call(&[json!("get"), json!("k")], 19), "v");
        assert_eq!(state.call(&[json!("get"), json!("k")], 20), "");
        for i in 0..80 {
            state.call(&[json!("set"), json!(i.to_string()), json!("v")], 21);
        }
        assert_eq!(state.0.len(), 64);
        let mut request = Request {
            plugin: fixture("cache test", Kind::Lyrico),
            method: "searchSongs".into(),
            argument: json!({}),
        };
        let left = Session::start(&request).unwrap();
        let right = Session::start(&request).unwrap();
        for (session, key) in [(left, "tag"), (right, "cover")] {
            let mut state = session.snapshot();
            state.call(&[json!("set"), json!(key), json!("ok")], 30);
            session.finish(state);
        }
        let mut state = Session::start(&request).unwrap().snapshot();
        assert_eq!(state.call(&[json!("get"), json!("tag")], 31), "ok");
        assert_eq!(state.call(&[json!("get"), json!("cover")], 31), "ok");
        request.plugin.id = "different".into();
        assert!(Session::start(&request).unwrap().snapshot().0.is_empty());
    }
}
