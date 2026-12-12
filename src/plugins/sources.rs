//! Run-local immutable inputs; workers never choose filesystem paths.
use super::Host;
use crate::artifacts::evidence::Snapshot;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct CapturedSource {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub snapshot: Snapshot,
    pub index: crate::artifacts::text::SourceIndex,
}
impl CapturedSource {
    pub(crate) fn text(&self) -> Result<&str, String> {
        std::str::from_utf8(&self.bytes).map_err(|_| "capability requires a UTF-8 source".into())
    }
}
const MIB: usize = 1_048_576;

#[derive(Clone)]
pub(crate) struct SourceCache {
    captures: BTreeMap<PathBuf, Result<Arc<CapturedSource>, String>>,
    aliases: BTreeMap<PathBuf, PathBuf>,
    bytes: usize,
    reserved_mib: u32,
    limit_mib: u32,
}
impl Default for SourceCache {
    fn default() -> Self {
        Self::new(crate::config::plugins::source_memory_mib())
    }
}
impl SourceCache {
    fn new(limit_mib: u32) -> Self {
        Self {
            captures: BTreeMap::new(),
            aliases: BTreeMap::new(),
            bytes: 0,
            reserved_mib: 0,
            limit_mib,
        }
    }
    pub(crate) fn remaining_mib(&self) -> u32 {
        self.limit_mib - self.reserved_mib
    }
    fn key(&mut self, path: &Path) -> Result<PathBuf, String> {
        if let Some(key) = self.aliases.get(path) {
            return Ok(key.clone());
        }
        let key = super::resolved_path(path)?;
        self.aliases.insert(path.into(), key.clone());
        Ok(key)
    }
    pub(crate) fn primary(
        &mut self,
        path: &Path,
        source: Option<&str>,
    ) -> Result<Arc<CapturedSource>, String> {
        match source {
            Some(source) => self.remember(path, source),
            None => self.capture(path),
        }
    }
    pub(crate) fn remember(
        &mut self,
        path: &Path,
        text: &str,
    ) -> Result<Arc<CapturedSource>, String> {
        let key = self.key(path)?;
        if !self.captures.contains_key(&key) {
            let required = units(text.len() as u64)?;
            if required > self.remaining_mib() {
                return Err(self.exhausted(required));
            }
            let captured = self.store(key.clone(), text.as_bytes().to_vec());
            self.captures.insert(key.clone(), captured);
        }
        self.captures.get(&key).ok_or("missing capture")?.clone()
    }
    pub(crate) fn set_primary(&mut self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let key = self.key(path)?;
        let previous_units = self.captured_mib(&key)?;
        let required = units(bytes.len() as u64)?;
        if required > self.remaining_mib() + previous_units {
            return Err(format!(
                "replacement needs {required} MiB; increase policy source_memory_mib (currently {})",
                self.limit_mib
            ));
        }
        if let Some(Ok(previous)) = self.captures.remove(&key) {
            self.bytes -= previous.bytes.len();
            self.reserved_mib -= units(previous.bytes.len() as u64)?;
        }
        let captured = self.store(key.clone(), bytes.to_vec());
        self.captures.insert(key, captured.clone());
        captured.map(|_| ())
    }
    fn captured_mib(&self, key: &Path) -> Result<u32, String> {
        self.captures
            .get(key)
            .and_then(|capture| capture.as_ref().ok())
            .map_or(Ok(0), |capture| units(capture.bytes.len() as u64))
    }
    /// How much more memory `bytes` of `path` would need, beyond a copy that a
    /// named source already holds.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn additional_mib(&mut self, path: &Path, bytes: u64) -> Result<u32, String> {
        let key = self.key(path)?;
        let required = units(bytes)?.saturating_sub(self.captured_mib(&key)?);
        if required > self.remaining_mib() {
            return Err(self.exhausted(required));
        }
        Ok(required)
    }
    fn store(&mut self, path: PathBuf, bytes: Vec<u8>) -> Result<Arc<CapturedSource>, String> {
        let required = units(bytes.len() as u64)?;
        if required > self.remaining_mib() {
            return Err(self.exhausted(required));
        }
        self.bytes += bytes.len();
        self.reserved_mib += required;
        Ok(Arc::new(CapturedSource {
            path,
            snapshot: Snapshot::new(&bytes),
            bytes,
            index: crate::artifacts::text::SourceIndex::default(),
        }))
    }
    fn exhausted(&self, required: u32) -> String {
        format!(
            "source needs {required} MiB, but only {} MiB remains after shared references; increase policy source_memory_mib (currently {})",
            self.remaining_mib(),
            self.limit_mib
        )
    }
    pub(crate) fn capture(&mut self, path: &Path) -> Result<Arc<CapturedSource>, String> {
        let key = self.key(path)?;
        if !self.captures.contains_key(&key) {
            let captured = (|| {
                let required = units(file_size(&key)?)?;
                if required > self.remaining_mib() {
                    return Err(self.exhausted(required));
                }
                let bytes = read_stable(&key, u64::from(self.remaining_mib()) * MIB as u64)?;
                self.store(key.clone(), bytes)
            })()
            .map_err(|e: String| format!("{}: {e}", key.display()));
            self.captures.insert(key.clone(), captured);
        }
        self.captures.get(&key).ok_or("missing capture")?.clone()
    }
}

/// Read a file of at most `maximum` bytes, and fail if it changes meanwhile.
///
/// # Errors
/// Reports an unreadable file, a longer one, and a change that the file's
/// metadata shows.
pub fn read_stable(path: &Path, maximum: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let before = file.metadata().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    (&file)
        .take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > maximum {
        return Err("source grew beyond its memory reservation during capture".into());
    }
    // Metadata says nothing about what a pipe already delivered.
    if before.is_file() {
        let after = file.metadata().map_err(|e| e.to_string())?;
        let current =
            std::fs::metadata(path).map_err(|e| format!("source changed during capture: {e}"))?;
        if !same_capture_metadata(&before, &after) || !same_capture_metadata(&after, &current) {
            return Err("source changed during capture; refresh required".into());
        }
    }
    Ok(bytes)
}

fn same_capture_metadata(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if before.dev() != after.dev() || before.ino() != after.ino() {
            return false;
        }
    }
    before.len() == after.len() && before.modified().ok() == after.modified().ok()
}

pub(super) fn units(bytes: u64) -> Result<u32, String> {
    u32::try_from(bytes.div_ceil(MIB as u64))
        .map_err(|_| "source size exceeds addressable memory budget".into())
}
pub(super) fn file_size(path: &Path) -> Result<u64, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err("source must be a regular file".into());
    }
    Ok(metadata.len())
}
impl Host {
    pub(crate) fn source_path(&self, primary: &Path, role: &str) -> Result<PathBuf, String> {
        if role == "primary" {
            return Ok(primary.to_path_buf());
        }
        self.settings()
            .sources
            .get(role)
            .map(|path| self.root.join(path))
            .ok_or_else(|| format!("unknown source role {role:?}"))
    }
    pub(crate) fn capture_references(&self) -> SourceCache {
        self.capture_sources(&[])
    }
    /// Capture the named sources, reading those in `buffers` from memory.
    pub(super) fn capture_sources(&self, buffers: &[(PathBuf, String)]) -> SourceCache {
        let mut cache = SourceCache::new(self.settings().source_memory_mib);
        // Shared reference files stay fixed while primary files are scheduled lazily.
        for path in self.settings().sources.values().map(|p| self.root.join(p)) {
            let resolved = super::resolved_path(&path);
            let buffer = buffers
                .iter()
                .find(|(open, _)| resolved.is_ok() && super::resolved_path(open) == resolved);
            let _ = match buffer {
                Some((_, text)) => cache.remember(&path, text),
                None => cache.capture(&path),
            };
        }
        cache
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn capture_race_detection_rejects_replaced_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        std::fs::write(&path, "before").unwrap();
        let opened = std::fs::File::open(&path).unwrap();
        let before = opened.metadata().unwrap();
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, "after replacement").unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        assert!(!same_capture_metadata(
            &before,
            &std::fs::metadata(&path).unwrap()
        ));
    }

    #[test]
    fn shares_captures_without_rereading_and_releases_at_run_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.json");
        std::fs::write(&path, "first").unwrap();
        let mut cache = SourceCache::default();
        let first = cache.capture(&path).unwrap();
        let weak = Arc::downgrade(&first);
        std::fs::write(&path, "second").unwrap();
        let second = cache.capture(&path).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(second.text().unwrap(), "first");
        assert_eq!(cache.bytes, 5);
        let next = SourceCache::default().capture(&path).unwrap();
        assert_eq!(next.text().unwrap(), "second");
        assert_ne!(next.snapshot, first.snapshot);
        drop(first);
        drop(second);
        drop(cache);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn capture_failures_and_byte_limits_are_explicit_and_stable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.json");
        let mut cache = SourceCache::new(2);
        let error = cache.capture(&path).err().unwrap();
        std::fs::write(&path, "now exists").unwrap();
        assert_eq!(cache.capture(&path).err().unwrap(), error);
        let large = dir.path().join("large.json");
        std::fs::write(&large, "x".repeat(2 * MIB + 1)).unwrap();
        assert!(
            cache
                .capture(&large)
                .err()
                .unwrap()
                .contains("source_memory_mib")
        );
        assert!(
            cache
                .capture(dir.path())
                .err()
                .unwrap()
                .contains("regular file")
        );
        let text = "x".repeat(MIB);
        for i in 0..2 {
            cache
                .remember(&dir.path().join(format!("{i}.json")), &text)
                .unwrap();
        }
        assert!(
            cache
                .remember(&dir.path().join("overflow.json"), "x")
                .err()
                .unwrap()
                .contains("source_memory_mib")
        );
    }

    #[test]
    fn fix_pass_replaces_a_primary_also_bound_as_a_reference() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.md");
        std::fs::write(&path, "original").unwrap();
        let mut cache = SourceCache::default();
        let original = cache.capture(&path).unwrap();
        cache.set_primary(&path, b"edited").unwrap();
        let current = cache.capture(&path).unwrap();
        assert_eq!(current.text().unwrap(), "edited");
        assert_eq!(original.text().unwrap(), "original");
        assert_ne!(current.snapshot, original.snapshot);
        assert_eq!(cache.bytes, "edited".len());
    }

    #[test]
    fn oversized_replacement_preserves_previous_capture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.md");
        std::fs::write(&path, "original").unwrap();
        let mut cache = SourceCache::new(1);
        cache.capture(&path).unwrap();
        assert!(
            cache
                .set_primary(&path, "x".repeat(MIB + 1).as_bytes())
                .unwrap_err()
                .contains("source_memory_mib")
        );
        assert_eq!(cache.capture(&path).unwrap().text().unwrap(), "original");
        cache.set_primary(&path, b"edited").unwrap();
        assert_eq!(cache.capture(&path).unwrap().text().unwrap(), "edited");
    }

    #[cfg(unix)]
    #[test]
    fn aliases_share_buffers_and_symlink_retargeting_cannot_change_a_capture() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.json");
        let second = dir.path().join("second.json");
        let alias = dir.path().join("alias.json");
        std::fs::write(&first, "one").unwrap();
        std::fs::write(&second, "two").unwrap();
        std::os::unix::fs::symlink(&first, &alias).unwrap();
        let mut cache = SourceCache::default();
        let captured = cache.capture(&alias).unwrap();
        assert!(Arc::ptr_eq(&captured, &cache.capture(&first).unwrap()));
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&second, &alias).unwrap();
        assert!(Arc::ptr_eq(&captured, &cache.capture(&alias).unwrap()));
        assert_eq!(cache.bytes, 3);
    }
}
