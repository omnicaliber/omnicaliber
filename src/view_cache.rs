//! Local reuse of complete derived views. Each slot holds one exact
//! input and its source map. Collisions evict an entry without sharing evidence.
use crate::{decision_cache::digest, extractors::Resolved, ocr::OcrBackend};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Default)]
struct Counts {
    hits: AtomicUsize,
    misses: AtomicUsize,
    skipped: AtomicUsize,
}

/// Use the source files' access policy for cached views.
#[derive(Clone, Debug)]
pub struct ViewCache {
    root: PathBuf,
    scope: String,
    namespace: String,
    ttl: Duration,
    counts: Arc<Counts>,
    pub(crate) diagnostics: Option<crate::cache_diagnostics::Diagnostics>,
}
impl PartialEq for ViewCache {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root && self.scope == other.scope && self.ttl == other.ttl
    }
}
impl Eq for ViewCache {}

const VERSION: &str = "view-cache-v1";
const LIMIT: u64 = 8 * 1024 * 1024;

struct Miss {
    _lock: File,
    path: PathBuf,
    key: String,
}

struct Lifetime {
    created: u64,
    ttl: u64,
}

impl Lifetime {
    fn check(&self, current: Option<u64>) -> Result<(), &'static str> {
        let age = current
            .and_then(|t| t.checked_sub(self.created))
            .ok_or("invalid_timestamp")?;
        if age >= self.ttl {
            return Err("expired");
        }
        Ok(())
    }
}

impl ViewCache {
    /// Scope extraction to this core version and the host cache namespace.
    #[must_use]
    pub fn new(directory: &std::path::Path, namespace: &str, ttl: Duration) -> Self {
        Self {
            root: directory.join("views"),
            namespace: namespace.into(),
            scope: serde_json::json!([VERSION, env!("CARGO_PKG_VERSION"), namespace]).to_string(),
            ttl,
            counts: Arc::default(),
            diagnostics: None,
        }
    }

    /// Counts across all clones, separate from paid decisions.
    #[must_use]
    pub fn statistics(&self) -> (usize, usize, usize) {
        (
            self.counts.hits.load(Relaxed),
            self.counts.misses.load(Relaxed),
            self.counts.skipped.load(Relaxed),
        )
    }

    pub(crate) fn skip_ocr(&self, image: &[u8], language: &str) {
        self.counts.skipped.fetch_add(1, Relaxed);
        if let Some(d) = &self.diagnostics {
            d.view(
                "image-ocr",
                "unsupported",
                image,
                serde_json::json!({"language":language}),
            );
        }
    }

    fn slot(&self, key: &str) -> io::Result<(File, PathBuf)> {
        let mut directory = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            directory.mode(0o700);
        }
        directory.recursive(true).create(&self.root)?;
        if let Some(directory) = self.root.parent() {
            crate::cache_directory::ignore_generated_files(directory);
        }
        let slot = self.root.join(&key[..3]);
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(slot.with_extension("lock"))?;
        let start = std::time::Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok((lock, slot))
    }

    pub(crate) fn reuse<T: Serialize + DeserializeOwned, E>(
        &self,
        step: &str,
        source: &[u8],
        settings: &impl Serialize,
        build: impl FnOnce() -> Result<T, E>,
        complete: impl Fn(&T) -> bool,
    ) -> Result<T, E> {
        self.reuse_as(step, source, settings, build, Some, |value| {
            complete(value).then_some((value, None)).ok_or("incomplete")
        })
    }

    // Some views need a fresh binding to the captured source on every read.
    pub(crate) fn reuse_as<T: Serialize + DeserializeOwned, V, E>(
        &self,
        step: &str,
        source: &[u8],
        settings: &impl Serialize,
        build: impl FnOnce() -> Result<V, E>,
        restore: impl FnOnce(T) -> Option<V>,
        reusable: impl Fn(&V) -> Result<(&T, Option<u64>), &'static str>,
    ) -> Result<V, E> {
        let miss = match self.lookup(step, source, settings, restore, |value| {
            reusable(value).map(|_| ())
        }) {
            Ok(value) => return Ok(value),
            Err(None) => return build(),
            Err(Some(miss)) => miss,
        };
        let value = build()?;
        self.save(step, &miss, reusable(&value));
        Ok(value)
    }

    pub(crate) async fn reuse_collection<V, E>(
        &self,
        source: &[u8],
        settings: &impl Serialize,
        build: impl Future<Output = Result<serde_json::Value, E>>,
        validate: impl Fn(serde_json::Value) -> Result<V, E>,
        complete: impl Fn(&V) -> Result<(), &'static str>,
    ) -> Result<V, E> {
        let step = "semantic_view";
        let key = match self.lookup(step, source, settings, |raw| validate(raw).ok(), &complete) {
            Ok(value) => return Ok(value),
            Err(None) => return validate(build.await?),
            // Release the slot before waiting for another process.
            Err(Some(miss)) => miss.key,
        };
        let raw = build.await?;
        let value = validate(raw.clone())?;
        match self.slot(&key) {
            Ok((lock, path)) => self.save(
                step,
                &Miss {
                    _lock: lock,
                    path,
                    key,
                },
                complete(&value).map(|()| (&raw, None)),
            ),
            Err(_) => self.skip_store(step, "store_error"),
        }
        Ok(value)
    }

    fn lookup<T: DeserializeOwned, V>(
        &self,
        step: &str,
        source: &[u8],
        settings: &impl Serialize,
        restore: impl FnOnce(T) -> Option<V>,
        complete: impl FnOnce(&V) -> Result<(), &'static str>,
    ) -> Result<V, Option<Miss>> {
        let identity = crate::artifacts::evidence::Snapshot::new(
            serde_json::json!([self.scope, settings, digest(source)])
                .to_string()
                .as_bytes(),
        );
        let key = identity.digest();
        let observe = |outcome| {
            if let Some(d) = &self.diagnostics {
                let name = match step {
                    "markdown" => "fields",
                    "html" => "format",
                    _ => "extractor",
                };
                d.view(
                    step,
                    outcome,
                    source,
                    serde_json::json!({
                        "namespace":self.namespace,
                        "version":[VERSION,env!("CARGO_PKG_VERSION")],
                        (name):settings
                    }),
                );
            }
        };
        let Ok((lock, path)) = self.slot(key) else {
            self.counts.skipped.fetch_add(1, Relaxed);
            observe("lookup_error");
            return Err(None);
        };
        match self
            .read(&path, key)
            .map(|(data, lifetime)| (restore(data), lifetime))
        {
            Ok((Some(value), lifetime)) => match complete(&value) {
                // Restoring the value and probing a provider can outlast a short TTL.
                Ok(()) => {
                    if let Err(reason) = lifetime.check(now()) {
                        observe(reason);
                    } else {
                        observe("hit");
                        self.counts.hits.fetch_add(1, Relaxed);
                        return Ok(value);
                    }
                }
                Err("incomplete") => observe("incomplete"),
                Err(reason) => {
                    // A later matching probe cannot undo a contradiction on this hit.
                    observe(reason);
                    self.counts.skipped.fetch_add(1, Relaxed);
                    return Err(None);
                }
            },
            Ok((None, _)) => observe("incomplete"),
            Err(outcome) => observe(outcome),
        }
        self.counts.misses.fetch_add(1, Relaxed);
        Err(Some(Miss {
            _lock: lock,
            path,
            key: key.into(),
        }))
    }

    fn save<T: Serialize>(
        &self,
        step: &str,
        miss: &Miss,
        data: Result<(&T, Option<u64>), &'static str>,
    ) {
        let stored = data.and_then(|(data, maximum)| {
            let ttl = self.ttl.as_secs().min(maximum.unwrap_or(u64::MAX));
            self.store(&miss.path, &miss.key, data, ttl)
                .map_err(|_| "store_error")
        });
        if let Err(reason) = stored {
            self.skip_store(step, reason);
        }
    }

    fn skip_store(&self, step: &str, reason: &str) {
        if let Some(d) = &self.diagnostics {
            d.record(serde_json::json!({"kind":"store","step":step,"outcome":reason}));
        }
        self.counts.skipped.fetch_add(1, Relaxed);
    }

    fn read<T: DeserializeOwned>(
        &self,
        path: &std::path::Path,
        key: &str,
    ) -> Result<(T, Lifetime), &'static str> {
        let file = File::open(path).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "absent"
            } else {
                "lookup_error"
            }
        })?;
        if file.metadata().map_err(|_| "lookup_error")?.len() > LIMIT {
            return Err("oversize");
        }
        let bytes = std::io::read_to_string(file).map_err(|_| "lookup_error")?;
        let (checksum, record) = bytes.split_once('\n').ok_or("invalid")?;
        if checksum != digest(record.as_bytes()) {
            return Err("invalid");
        }
        let (header, data) = record.split_once('\n').ok_or("invalid")?;
        let (stored, created, ttl): (String, u64, u64) =
            serde_json::from_str(header).map_err(|_| "invalid")?;
        if stored != key {
            return Err("slot_collision");
        }
        let lifetime = Lifetime {
            created,
            ttl: ttl.min(self.ttl.as_secs()),
        };
        lifetime.check(now())?;
        Ok((serde_json::from_str(data).map_err(|_| "invalid")?, lifetime))
    }

    fn store(
        &self,
        path: &std::path::Path,
        key: &str,
        value: &impl Serialize,
        ttl: u64,
    ) -> io::Result<()> {
        let created = now().ok_or_else(|| io::Error::other("clock unavailable"))?;
        let mut data = serde_json::to_vec(&(key, created, ttl))?;
        data.push(b'\n');
        serde_json::to_writer(Limited(&mut data), value)?;
        if data.len() as u64 + 44 > LIMIT {
            return Err(io::Error::other("view too large"));
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        writeln!(file, "{}", digest(&data))?;
        file.write_all(&data)?;
        file.persist(path)?;
        Ok(())
    }
}

struct Limited<'a>(&'a mut Vec<u8>);
impl Write for Limited<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (self.0.len() + bytes.len()) as u64 > LIMIT {
            return Err(io::Error::other("view too large"));
        }
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

pub(crate) fn settings(name: &str, resolved: &Resolved) -> Option<serde_json::Value> {
    let program = match resolved.executable_file().ok()? {
        Some(path) => {
            if !crate::extractors::runnable(&path) {
                return None;
            }
            let bytes = fs::read(&path).ok()?;
            path.to_str()?;
            Some((path, digest(&bytes)))
        }
        None => None,
    };
    Some(serde_json::json!([
        name,
        resolved.backend,
        resolved.executable,
        resolved.language,
        resolved.output_limit,
        program,
        resolved.timeout
    ]))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct OutputCache {
    no_store: bool,
    ttl_seconds: Option<u64>,
}

pub(crate) struct Captured<T> {
    pub value: T,
    pub stdout: String,
    cache: OutputCache,
}

impl<T> Captured<T> {
    pub(crate) fn decode<I: DeserializeOwned>(
        stdout: String,
        name: &str,
        validate: impl FnOnce(I) -> Result<T, String>,
    ) -> Result<Self, String> {
        let invalid = |error| format!("invalid {name} JSON: {error}");
        let crate::adapter_process::UniqueValue(mut json) =
            serde_json::from_str(&stdout).map_err(invalid)?;
        let cache = match json
            .as_object_mut()
            .and_then(|object| object.remove("cache"))
        {
            None => OutputCache::default(),
            Some(metadata)
                if metadata.is_object()
                    && metadata
                        .get("ttl_seconds")
                        .is_none_or(serde_json::Value::is_u64) =>
            {
                serde_json::from_value(metadata).map_err(invalid)?
            }
            Some(_) => return Err(format!("invalid {name} JSON: invalid cache metadata")),
        };
        let value = validate(serde_json::from_value(json).map_err(invalid)?)?;
        Ok(Self {
            value,
            stdout,
            cache,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CommandStep {
    pub step: &'static str,
    pub resolved: Resolved,
    pub cancel: crate::cancellation::Cancellation,
    pub cache: ViewCache,
}

impl CommandStep {
    fn identity(&self, args: &[&str]) -> Result<serde_json::Value, &'static str> {
        use crate::extractors::CacheKey;
        if self.resolved.cache_key == Some(CacheKey::Disabled) {
            return Err("disabled");
        }
        let host = settings(self.step, &self.resolved).ok_or("unsupported")?;
        let provider = if self.resolved.cache_key == Some(CacheKey::Provider) {
            Some(self.provider_key(args).ok_or("unknown_dependency")?)
        } else {
            None
        };
        Ok(serde_json::json!([host, args, provider]))
    }

    fn provider_key(&self, settings: &[&str]) -> Option<String> {
        let mut args = vec!["--cache-key"];
        args.extend_from_slice(settings);
        let reply = crate::adapter_process::run_bounded_diagnostics(
            self.resolved.executable.as_deref()?,
            &args,
            None,
            "provider cache key",
            self.resolved.timeout,
            Some(&self.cancel),
            Some(4096),
        )
        .ok()?;
        let key: String = serde_json::from_str(&reply.stdout).ok()?;
        (!key.trim().is_empty() && reply.stderr.trim().is_empty()).then(|| digest(key.as_bytes()))
    }

    pub(crate) fn run<T>(
        &self,
        args: &[&str],
        source: &[u8],
        build: impl FnOnce() -> Result<Captured<T>, String>,
        restore: impl FnOnce(String) -> Option<Captured<T>>,
        complete: impl Fn(&T) -> bool,
    ) -> Result<Captured<T>, String> {
        let identity = match self.identity(args) {
            Ok(identity) => identity,
            Err(reason) => {
                self.cache.counts.skipped.fetch_add(1, Relaxed);
                if let Some(d) = &self.cache.diagnostics {
                    d.view(self.step, reason, source, serde_json::Value::Null);
                }
                return build();
            }
        };
        self.cache
            .reuse_as(self.step, source, &identity, build, restore, |output| {
                if !complete(&output.value) {
                    return Err("incomplete");
                }
                if output.cache.no_store || output.cache.ttl_seconds == Some(0) {
                    return Err("no_store");
                }
                // A slot wait or the extraction itself can span a model change.
                if self.identity(args)? != identity {
                    return Err("dependency_changed");
                }
                Ok((&output.stdout, output.cache.ttl_seconds))
            })
    }
}

pub(crate) struct UncachedOcr {
    pub diagnostics: crate::cache_diagnostics::Diagnostics,
    pub backend: Box<dyn OcrBackend + Send + Sync>,
    pub outcome: &'static str,
}
impl OcrBackend for UncachedOcr {
    fn recognize(
        &self,
        image: &[u8],
        language: &str,
    ) -> Result<crate::artifacts::image::Document, String> {
        self.diagnostics.view(
            "image-ocr",
            self.outcome,
            image,
            serde_json::json!({"language":language}),
        );
        self.backend.recognize(image, language)
    }
}

pub(crate) struct CachedOcr {
    pub cache: ViewCache,
    pub settings: serde_json::Value,
    pub backend: Box<dyn OcrBackend + Send + Sync>,
}
impl OcrBackend for CachedOcr {
    fn recognize(
        &self,
        image: &[u8],
        language: &str,
    ) -> Result<crate::artifacts::image::Document, String> {
        self.cache.reuse(
            "image-ocr",
            image,
            &(&self.settings, language),
            || self.backend.recognize(image, language),
            |_| true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_readers_build_once_and_reject_stale_dependencies() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let open = |namespace, ttl| ViewCache::new(dir.path(), namespace, Duration::from_secs(ttl));
        let calls = AtomicUsize::new(0);
        let check = |cache: ViewCache, source: &[u8], settings: &str| {
            let result = cache.reuse(
                "test",
                source,
                &settings,
                || {
                    calls.fetch_add(1, Relaxed);
                    Ok::<_, ()>(42)
                },
                |_| true,
            );
            assert_eq!(result, Ok(42));
        };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| check(open("a", 60), b"one", "eng"));
            }
        });
        assert_eq!(calls.load(Relaxed), 1);
        check(open("a", 60), b"two", "eng");
        check(open("a", 60), b"one", "fra");
        check(open("b", 60), b"one", "eng");
        check(open("a", 0), b"one", "eng");
        check(open("a", 60), b"one", "eng");
        assert_eq!(calls.load(Relaxed), 6);
        Ok(())
    }

    #[test]
    fn malformed_cache_metadata_cannot_grant_storage() {
        for metadata in [
            "null",
            "[]",
            r#"{"ttl_seconds":null}"#,
            r#"{"ttl_seconds":-1}"#,
            r#"{"no_store":true,"no_store":false}"#,
            r#"{"store":true}"#,
        ] {
            let stdout = format!(r#"{{"cache":{metadata}}}"#);
            assert!(Captured::decode(stdout, "test", Ok::<serde_json::Value, String>).is_err());
        }
    }

    #[test]
    fn slow_validation_cannot_renew_a_hit() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = ViewCache::new(dir.path(), "test", Duration::from_secs(1));
        let load = |current| {
            cache.reuse(
                "test",
                b"one",
                &"md",
                || Ok::<_, ()>(current),
                |value| {
                    if *value != current {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    true
                },
            )
        };
        assert_eq!(load(1), Ok(1));
        assert_eq!(load(2), Ok(2));
        assert_eq!(cache.statistics(), (0, 2, 0));
        Ok(())
    }

    #[test]
    fn entry_can_expire_during_validation() {
        let lifetime = Lifetime {
            created: 100,
            ttl: 5,
        };
        assert_eq!(lifetime.check(Some(104)), Ok(()));
        assert_eq!(lifetime.check(Some(105)), Err("expired"));
        assert_eq!(lifetime.check(Some(99)), Err("invalid_timestamp"));
        assert_eq!(lifetime.check(None), Err("invalid_timestamp"));
    }

    #[test]
    fn output_lifetime_caps_storage_and_expires_at_the_boundary() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = ViewCache::new(dir.path(), "test", Duration::from_secs(60));
        for (maximum, expected) in [(12, 12), (90, 60)] {
            let load = || {
                cache.reuse_as(
                    "test",
                    b"one",
                    &maximum,
                    || Ok::<_, ()>(42),
                    Some,
                    |v| Ok((v, Some(maximum))),
                )
            };
            assert_eq!(load(), Ok(42));
            let path = fs::read_dir(&cache.root)?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| p.extension().is_none())
                .ok_or_else(|| io::Error::other("no entry"))?;
            let bytes = fs::read_to_string(&path)?;
            let header = bytes
                .lines()
                .nth(1)
                .ok_or_else(|| io::Error::other("no header"))?;
            let (key, _, ttl): (String, u64, u64) = serde_json::from_str(header)?;
            assert_eq!(ttl, expected);
            let created = now().ok_or_else(|| io::Error::other("clock"))? - ttl;
            let record = format!("{}\n42", serde_json::to_string(&(key, created, ttl))?);
            fs::write(&path, format!("{}\n{record}", digest(record.as_bytes())))?;
            assert_eq!(load(), Ok(42));
            fs::remove_file(path)?;
        }
        assert_eq!(cache.statistics(), (0, 4, 0));
        Ok(())
    }

    #[test]
    fn partial_and_broken_views_are_rebuilt() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = ViewCache::new(dir.path(), "test", Duration::from_secs(60));
        let load = |value| cache.reuse("test", b"one", &"md", || Ok::<_, ()>(value), |v| *v > 0);
        assert_eq!(load(0), Ok(0));
        assert_eq!(load(1), Ok(1));
        assert_eq!(load(2), Ok(1));
        for file in fs::read_dir(&cache.root)? {
            let path = file?.path();
            if path.extension().is_none() {
                fs::write(path, b"damaged")?;
            }
        }
        assert_eq!(load(2), Ok(2));
        assert_eq!(cache.statistics(), (1, 3, 1));
        Ok(())
    }
}
