//! Local reuse of complete derived views. Each slot holds one exact
//! input and its source map. Collisions evict an entry without sharing evidence.
use crate::{decision_cache::digest, extractors::Resolved, ocr::OcrBackend};
use serde::{Serialize, de::DeserializeOwned};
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
        let Ok((_lock, path)) = self.slot(key) else {
            self.counts.skipped.fetch_add(1, Relaxed);
            observe("lookup_error");
            return build();
        };
        match self.read(&path, key) {
            Ok(value) if complete(&value) => {
                observe("hit");
                self.counts.hits.fetch_add(1, Relaxed);
                return Ok(value);
            }
            Ok(_) => observe("incomplete"),
            Err(outcome) => observe(outcome),
        }
        self.counts.misses.fetch_add(1, Relaxed);
        let value = build()?;
        let complete = complete(&value);
        if !complete || self.store(&path, key, &value).is_err() {
            if let Some(d) = &self.diagnostics {
                d.record(serde_json::json!({"kind":"store","step":step,"outcome":if complete {"store_error"} else {"incomplete"}}));
            }
            self.counts.skipped.fetch_add(1, Relaxed);
        }
        Ok(value)
    }

    fn read<T: DeserializeOwned>(
        &self,
        path: &std::path::Path,
        key: &str,
    ) -> Result<T, &'static str> {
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
        let age = now()
            .and_then(|t| t.checked_sub(created))
            .ok_or("invalid_timestamp")?;
        if age >= ttl.min(self.ttl.as_secs()) {
            return Err("expired");
        }
        serde_json::from_str(data).map_err(|_| "invalid")
    }

    fn store(&self, path: &std::path::Path, key: &str, value: &impl Serialize) -> io::Result<()> {
        let created = now().ok_or_else(|| io::Error::other("clock unavailable"))?;
        let mut data = serde_json::to_vec(&(key, created, self.ttl.as_secs()))?;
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
