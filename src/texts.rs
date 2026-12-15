//! Text that core reads instead of files on disk, such as fixed text that a run
//! hasn't written.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
};

/// The content of files by path, whether or not they exist. Clones share it, so
/// every reader of a run sees a change.
#[derive(Clone, Default)]
pub struct Texts(Arc<RwLock<BTreeMap<PathBuf, Arc<[u8]>>>>);

impl Texts {
    /// Hold `texts`, each with its path.
    pub fn new<T: Into<Vec<u8>>>(texts: impl IntoIterator<Item = (PathBuf, T)>) -> Self {
        let held = Self::default();
        for (path, text) in texts {
            let text: Vec<u8> = text.into();
            held.insert(&path, text);
        }
        held
    }

    /// The text to read instead of the file that `path` leads to.
    pub(crate) fn get(&self, path: &Path) -> Option<Arc<[u8]>> {
        let texts = self.0.read().unwrap_or_else(PoisonError::into_inner);
        // Resolving a path reads the disk, and most runs hold no text.
        if texts.is_empty() {
            return None;
        }
        texts.get(&key(path)).cloned()
    }

    pub(crate) fn insert(&self, path: &Path, text: impl Into<Arc<[u8]>>) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key(path), text.into());
    }

    /// Read the disk again for `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn remove(&self, path: &Path) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key(path));
    }

    /// A copy that later changes to `self` don't reach.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn snapshot(&self) -> Self {
        let texts = self.0.read().unwrap_or_else(PoisonError::into_inner);
        Self(Arc::new(RwLock::new(texts.clone())))
    }

    /// The resolved path of each text.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        let texts = self.0.read().unwrap_or_else(PoisonError::into_inner);
        texts.keys().cloned().collect()
    }
}

/// Every path that leads to one file has one key, even before the file exists.
fn key(path: &Path) -> PathBuf {
    crate::plugins::resolved_path(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::Texts;

    #[test]
    fn a_text_stands_for_its_file_under_every_path_that_leads_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("a.md"), "disk").unwrap();
        std::fs::create_dir(root.join("docs")).unwrap();
        let texts = Texts::new([
            (root.join("a.md"), "held"),
            (root.join("new/b.md"), "no file"),
        ]);
        let held = |path: &str| texts.get(&root.join(path)).map(|text| text.to_vec());
        assert_eq!(held("docs/../a.md").as_deref(), Some(&b"held"[..]));
        assert_eq!(held("new/b.md").as_deref(), Some(&b"no file"[..]));
        assert_eq!(held("c.md"), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("a.md"), root.join("link.md")).unwrap();
            assert_eq!(held("link.md").as_deref(), Some(&b"held"[..]));
        }
        let before = texts.snapshot();
        texts.remove(&root.join("a.md"));
        assert_eq!(held("a.md"), None);
        assert!(before.get(&root.join("a.md")).is_some());
    }
}
