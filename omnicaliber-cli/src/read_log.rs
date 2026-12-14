//! Paths that a run looked up outside its inputs, for a host that reruns on change.
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// Symlinks to follow for one path. Linux has the same limit.
const MAX_HOPS: usize = 40;

/// Collects paths from the code that reads them. The default log keeps nothing,
/// for a host that runs once. Clones share one log.
#[derive(Clone, Default)]
pub(crate) struct ReadLog(Option<Arc<Mutex<BTreeSet<PathBuf>>>>);

impl ReadLog {
    /// A log that keeps what it is told.
    pub(crate) fn recording() -> Self {
        Self(Some(Arc::default()))
    }

    /// Record a path whose existence or content a result depends on. Call this
    /// for a path that isn't there too, because creating it changes the result.
    pub(crate) fn note(&self, path: &Path) {
        // Only an empty path fails, and it names no file.
        if let Some(log) = &self.0
            && let Ok(path) = std::path::absolute(path)
        {
            log.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(path);
        }
    }

    /// Record a path below `root` and the symlinks inside `root` that lead to it,
    /// because replacing one changes the result too. `root` must have no symlinks
    /// of its own.
    pub(crate) fn note_below(&self, root: &Path, path: &str) {
        if self.0.is_none() {
            return;
        }
        let names = |path: &Path| -> Vec<OsString> {
            let parts = path.components().rev();
            parts
                .filter(|part| *part != Component::CurDir)
                .map(|part| part.as_os_str().to_owned())
                .collect()
        };
        let mut reached = root.to_path_buf();
        let mut rest = names(Path::new(path));
        let mut hops = 0;
        while let Some(name) = rest.pop() {
            if name == ".." {
                reached.pop();
                continue;
            }
            // The first part of an absolute target replaces what was reached.
            reached.push(name);
            let Ok(target) = std::fs::read_link(&reached) else {
                continue;
            };
            if reached.starts_with(root) {
                self.note(&reached);
            }
            hops += 1;
            if hops > MAX_HOPS {
                return;
            }
            reached.pop();
            rest.extend(names(&target));
        }
        self.note(&reached);
    }

    /// Remove and return the recorded paths.
    pub(crate) fn take(&self) -> BTreeSet<PathBuf> {
        self.0.as_ref().map_or_else(BTreeSet::new, |log| {
            std::mem::take(&mut *log.lock().unwrap_or_else(PoisonError::into_inner))
        })
    }
}
