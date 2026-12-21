//! Local observations for document checks. The host owns every partition key.
use super::{
    Host, Worker,
    protocol::{CacheCall, CacheCallAction},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Byte ceilings for the store, a plugin across all scopes and one encoded row.
#[derive(Clone, Copy)]
pub struct CacheLimits {
    /// Includes the staging file used for replacement.
    pub total: usize,
    /// Counts all versions, projects and rules with one plugin ID.
    pub plugin: usize,
    /// Includes the key and host metadata.
    pub entry: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            total: 8 << 20,
            plugin: 512 << 10,
            entry: 64 << 10,
        }
    }
}

#[derive(Clone)]
pub(super) struct Store {
    directory: PathBuf,
    trust: String,
    shared_project: Option<PathBuf>,
    limits: CacheLimits,
}

impl Host {
    /// Grant local storage in a private directory controlled by the caller.
    /// Use distinct trust labels for different visibility and permission sets.
    #[must_use]
    pub fn with_worker_cache(
        mut self,
        directory: PathBuf,
        trust: String,
        limits: CacheLimits,
    ) -> Self {
        self.cache = (!trust.is_empty()).then_some(Store {
            directory,
            trust,
            shared_project: None,
            limits,
        });
        self
    }

    /// Grant storage across trusted checkouts for the same project within a repository.
    /// The caller must isolate the directory by repository and access policy.
    ///
    /// # Errors
    /// Rejects a configuration root outside the checkout or an empty trust label.
    pub fn with_worktree_worker_cache(
        self,
        directory: PathBuf,
        trust: String,
        limits: CacheLimits,
        checkout: &std::path::Path,
    ) -> Result<Self, String> {
        let project = self.root.canonicalize().map_err(|e| e.to_string())?;
        let checkout = checkout.canonicalize().map_err(|e| e.to_string())?;
        let relative = project
            .strip_prefix(&checkout)
            .map_err(|_| "worker cache project must be inside the Git checkout")?;
        let mut host = self.with_worker_cache(directory, trust, limits);
        host.cache
            .as_mut()
            .ok_or("worker cache needs a trust label")?
            .shared_project = Some(relative.to_owned());
        Ok(host)
    }

    pub(super) fn partition(&self, worker: &Worker) -> Option<Partition> {
        let store = self.cache.clone()?;
        let manifest = &worker.manifest;
        let root = match &store.shared_project {
            Some(project) => project.clone(),
            None => self.root.canonicalize().ok()?,
        };
        let scope = super::planning::digest(&json!([
            root.to_str()?,
            store.trust,
            manifest.component_digest,
            manifest.version,
        ]))
        .ok()?;
        Some(Partition {
            store,
            plugin: manifest.id.clone(),
            pending: Arc::default(),
            wait: (worker.timeout / 4).min(Duration::from_secs(1)),
            scope,
        })
    }
}

#[derive(Clone)]
pub(super) struct Partition {
    store: Store,
    plugin: String,
    scope: String,
    pending: Arc<Mutex<Pending>>,
    wait: Duration,
}

#[derive(Default)]
struct Pending {
    file: Option<fs::File>,
    waited: bool,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    plugin: String,
    scope: String,
    source: String,
    revision: String,
    observed: u64,
    ttl: u32,
    value: String,
}

pub(super) fn answer(partition: Option<&Partition>, message: Value) -> Value {
    let Some(partition) = partition else {
        return json!({"status":"disabled"});
    };
    // A callback ends the preceding claim. Keep its file open through publication.
    let Ok(mut pending) = partition.pending.lock() else {
        return json!({"status":"unavailable"});
    };
    let previous = pending.file.take();
    let Ok(call) = serde_json::from_value::<CacheCall>(message) else {
        return json!({"status":"invalid"});
    };
    if call.source.is_empty()
        || call.revision.is_empty()
        || call.operation != "cache@1"
        || (call.action == CacheCallAction::Put) != call.value.is_some()
    {
        return json!({"status":"invalid"});
    }
    if call.source.len() + call.revision.len() + call.value.as_ref().map_or(0, String::len)
        > partition.store.limits.entry
    {
        return json!({"status":"oversized"});
    }
    if call.action == CacheCallAction::Get {
        drop(previous);
    }
    partition
        .coordinate(call, &mut pending, std::thread::sleep)
        .unwrap_or_else(|_| json!({"status":"unavailable"}))
}

fn needs_fetch(reply: &Value) -> bool {
    matches!(reply["status"].as_str(), Some("miss" | "expired"))
}

fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

impl Partition {
    fn coordinate(
        &self,
        call: CacheCall,
        pending: &mut Pending,
        mut pause: impl FnMut(Duration),
    ) -> io::Result<Value> {
        if call.action != CacheCallAction::Get || call.ttl_seconds == 0 {
            return self.transact(call);
        }
        let first = self.transact(call.clone())?;
        if !needs_fetch(&first) {
            return Ok(first);
        }
        let directory = self.store.directory.join("claims");
        let key = json!([self.plugin, self.scope, call.source, call.revision]).to_string();
        let path = crate::cache_directory::pending_slot(&directory, &key);
        let Ok(file) = fs::create_dir_all(directory)
            .and_then(|()| private_file().create(true).truncate(false).open(path))
        else {
            return Ok(first);
        };
        let start = Instant::now();
        let can_wait = !pending.waited;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if can_wait && start.elapsed() < self.wait => {
                    pending.waited = true;
                    pause(Duration::from_millis(10).min(self.wait.saturating_sub(start.elapsed())));
                }
                Err(_) => return Ok(first),
            }
        }
        // Another producer may have published between our read and the claim.
        let current = self.transact(call)?;
        if needs_fetch(&current) {
            pending.file = Some(file);
        }
        Ok(current)
    }

    fn transact(&self, call: CacheCall) -> io::Result<Value> {
        let directory = &self.store.directory;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.recursive(true).create(directory)?;
        let lock = private_file()
            .create(true)
            .truncate(false)
            .open(directory.join("lock"))?;
        let start = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(2) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => return Err(error.into()),
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        self.apply(call, now)
    }

    fn apply(&self, call: CacheCall, now: u64) -> io::Result<Value> {
        let limits = self.store.limits;
        let directory = &self.store.directory;
        let path = directory.join("entries");
        let bytes = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= (limits.total / 2) as u64 => {
                fs::read(&path)?
            }
            Ok(_) => return Ok(json!({"status":"full"})),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut next = Vec::new();
        let mut used = 0;
        for line in bytes.split_inclusive(|&b| b == b'\n') {
            let row: Entry = serde_json::from_slice(line)?;
            let own = row.plugin == self.plugin;
            let same_source = own && row.scope == self.scope && row.source == call.source;
            let matches = same_source && row.revision == call.revision;
            let age = now.checked_sub(row.observed);
            if call.action == CacheCallAction::Get {
                if matches {
                    let ttl = u64::from(call.ttl_seconds.min(row.ttl));
                    return Ok(match age {
                        Some(age) if age < ttl => {
                            json!({"status":"hit","age_seconds":age,"value":row.value})
                        }
                        Some(age) => json!({"status":"expired","age_seconds":age}),
                        None => json!({"status":"expired"}),
                    });
                }
                continue;
            }
            if matches
                || (same_source && call.action == CacheCallAction::Invalidate)
                || age.is_some_and(|value| value >= u64::from(row.ttl))
            {
                continue;
            }
            if own {
                used += line.len();
            }
            next.extend_from_slice(line);
        }
        if call.action == CacheCallAction::Get {
            return Ok(json!({"status":"miss"}));
        }
        let status = if let Some(value) = call.value {
            let start = next.len();
            serde_json::to_writer(
                &mut next,
                &Entry {
                    plugin: self.plugin.clone(),
                    scope: self.scope.clone(),
                    source: call.source,
                    revision: call.revision,
                    observed: now,
                    ttl: call.ttl_seconds,
                    value,
                },
            )?;
            next.push(b'\n');
            let size = next.len() - start;
            if size > limits.entry {
                return Ok(json!({"status":"oversized"}));
            }
            if size + used > limits.plugin || next.len() > limits.total / 2 {
                return Ok(json!({"status":"full"}));
            }
            "stored"
        } else {
            "invalidated"
        };
        // A crash can leave one staging file. Reuse its name under the same lock.
        let temp = directory.join("pending");
        if let Err(error) = fs::remove_file(&temp)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let mut file = private_file().create_new(true).open(&temp)?;
        file.write_all(&next)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, path)?;
        Ok(json!({"status":status}))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;

    fn partition(dir: &tempfile::TempDir, plugin: &str, scope: &str) -> Partition {
        Partition {
            store: Store {
                directory: dir.path().to_owned(),
                trust: "local".into(),
                shared_project: None,
                limits: CacheLimits {
                    total: 2048,
                    plugin: 512,
                    entry: 220,
                },
            },
            scope: scope.into(),
            pending: Arc::default(),
            wait: Duration::from_secs(1),
            plugin: plugin.into(),
        }
    }

    fn call(key: &str, value: Option<&str>) -> Value {
        json!({"operation":"cache@1","id":"test","source":key,"revision":"1",
               "ttl_seconds":60,"action":if value.is_some() {"put"} else {"get"}, "value":value})
    }

    #[test]
    fn original_expiry_reader_limit_and_invalidation() {
        let dir = tempfile::tempdir().unwrap();
        let cache = partition(&dir, "a", "project");
        let at = |message: Value, now| {
            let result = cache
                .apply(serde_json::from_value(message).unwrap(), now)
                .unwrap();
            let reply = json!({"id":"test","result":result});
            let decoded: crate::plugins::protocol::CacheReply =
                serde_json::from_value(reply.clone()).unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), reply);
            result
        };
        at(call("tags", Some("one")), 100);
        let mut request = call("tags", None);
        assert_eq!(at(request.clone(), 110)["age_seconds"], 10);
        request["ttl_seconds"] = json!(10);
        assert_eq!(at(request.clone(), 110)["status"], "expired");
        request["ttl_seconds"] = json!(600);
        assert_eq!(at(request.clone(), 160)["status"], "expired");
        assert_eq!(at(request.clone(), 99)["status"], "expired");
        request["revision"] = json!("2");
        assert_eq!(at(request.clone(), 110)["status"], "miss");
        at(call("other", Some("two")), 110);
        request["action"] = json!("invalidate");
        assert_eq!(at(request, 110)["status"], "invalidated");
        assert_eq!(at(call("tags", None), 110)["status"], "miss");
        assert_eq!(at(call("other", None), 110)["value"], "two");
    }

    #[test]
    fn waiting_reader_rechecks_after_the_producer_publishes() {
        let dir = tempfile::tempdir().unwrap();
        let producer = partition(&dir, "a", "project");
        let reader = partition(&dir, "a", "project");
        let get = call("tags", None);
        assert_eq!(answer(Some(&producer), get.clone())["status"], "miss");

        let mut pending = Pending::default();
        let reply = reader
            .coordinate(serde_json::from_value(get).unwrap(), &mut pending, |_| {
                let result = answer(Some(&producer), call("tags", Some("fresh")));
                assert_eq!(result["status"], "stored");
            })
            .unwrap();

        assert!(pending.waited);
        assert_eq!(reply["status"], "hit");
        assert_eq!(reply["value"], "fresh");
        assert!(pending.file.is_none());
    }

    #[test]
    fn stalled_producer_allows_fallback_and_releases_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let producer = partition(&dir, "a", "project");
        let mut reader = partition(&dir, "a", "project");
        reader.wait = Duration::from_millis(20);
        let get = || call("tags", None);
        assert_eq!(answer(Some(&producer), get())["status"], "miss");
        assert!(producer.pending.lock().unwrap().file.is_some());
        assert_eq!(answer(Some(&reader), get())["status"], "miss");
        assert!(reader.pending.lock().unwrap().waited);
        assert!(reader.pending.lock().unwrap().file.is_none());
        let other = partition(&dir, "a", "other");
        assert_eq!(
            answer(Some(&other), call("tags", Some("private")))["status"],
            "stored"
        );
        drop(producer);
        assert_eq!(answer(Some(&reader), get())["status"], "miss");
        assert!(reader.pending.lock().unwrap().file.is_some());
        assert_eq!(
            answer(Some(&reader), call("tags", Some("fresh")))["status"],
            "stored"
        );
        assert!(reader.pending.lock().unwrap().file.is_none());
        let mut bypass = get();
        bypass["ttl_seconds"] = json!(0);
        assert_eq!(answer(Some(&reader), bypass)["status"], "expired");
        assert!(reader.pending.lock().unwrap().file.is_none());
    }

    #[test]
    fn claim_failure_preserves_miss_and_storage_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("claims"), "blocked").unwrap();
        let cache = partition(&dir, "a", "project");
        let get = || answer(Some(&cache), call("key", None));
        assert_eq!(get()["status"], "miss");
        assert_eq!(
            answer(Some(&cache), call("key", Some("ok")))["status"],
            "stored"
        );
        assert_eq!(get()["value"], "ok");
        fs::write(dir.path().join("entries"), "broken").unwrap();
        assert_eq!(get()["status"], "unavailable");
    }

    #[test]
    fn concurrent_writers_share_limits_across_scopes_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let other = partition(&dir, "b", "project");
        let cache = partition(&dir, "a", "project");
        let get = call("key", None);
        assert_eq!(answer(None, get.clone())["status"], "disabled");
        assert_eq!(
            answer(Some(&other), call("key", Some("private")))["status"],
            "stored"
        );
        assert_eq!(answer(Some(&cache), get.clone())["status"], "miss");
        assert_eq!(
            answer(Some(&cache), call("key", Some(&"x".repeat(200))))["status"],
            "oversized"
        );
        for _ in 0..16 {
            assert_eq!(
                answer(Some(&cache), call("key", Some("ok")))["status"],
                "stored"
            );
        }
        let version = partition(&dir, "a", "new");
        assert_eq!(answer(Some(&version), get.clone())["status"], "miss");
        std::thread::scope(|threads| {
            for index in 0..20 {
                let writer = if index % 2 == 0 { &version } else { &cache };
                threads.spawn(move || {
                    let result = answer(Some(writer), call(&index.to_string(), Some("x")));
                    assert!(matches!(result["status"].as_str(), Some("stored" | "full")));
                });
            }
        });
        let restarted = partition(&dir, "a", "new");
        assert_eq!(
            answer(Some(&restarted), call("new", Some("x")))["status"],
            "full"
        );
        assert_eq!(answer(Some(&other), get.clone())["value"], "private");
        assert_eq!(answer(Some(&cache), get)["value"], "ok");
        let rows = fs::read_to_string(dir.path().join("entries")).unwrap();
        assert!(rows.len() <= 1024);
        assert!(
            rows.split_inclusive('\n')
                .filter(|line| line.contains("\"plugin\":\"a\""))
                .map(str::len)
                .sum::<usize>()
                <= 512
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
        let mut limited = partition(&dir, "c", "project");
        limited.store.limits.total = rows.len() * 2;
        assert_eq!(
            answer(Some(&limited), call("key", Some("ok")))["status"],
            "full"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("entries")).unwrap(),
            rows
        );
    }
}
