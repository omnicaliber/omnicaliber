//! Compare working files with a pinned Git commit for hypothetical reuse estimates.
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// A commit whose unchanged files an estimate counts as already checked.
#[derive(Clone)]
pub struct GitBaseline {
    root: PathBuf,
    /// The resolved commit.
    pub commit: String,
}
impl GitBaseline {
    /// Find the commit that `reference` names in the current directory's repository.
    ///
    /// # Errors
    /// Reports a directory outside a repository, and a name that is no commit.
    pub fn resolve(reference: &str) -> Result<Self, String> {
        let root = git(&["rev-parse", "--show-toplevel"])?;
        let root = PathBuf::from(root.trim_end());
        let commit = git(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])?;
        Ok(Self {
            root: root.canonicalize().map_err(|e| e.to_string())?,
            commit: commit.trim().into(),
        })
    }

    /// Whether the file at `path` has the bytes that it had at the commit.
    ///
    /// # Errors
    /// Reports a file that can't be read, and Git when it can't run.
    pub fn unchanged(&self, path: &Path) -> Result<bool, String> {
        let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Ok(false);
        }
        let absolute = path.canonicalize().map_err(|e| e.to_string())?;
        let Ok(relative) = absolute.strip_prefix(&self.root) else {
            return Ok(false);
        };
        let relative = relative
            .to_str()
            .ok_or("Git comparison requires UTF-8 paths")?;
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["show", &format!("{}:{relative}", self.commit)])
            .output()
            .map_err(|e| format!("cannot read Git baseline: {e}"))?;
        // New files and paths absent at the baseline require a full check.
        if !output.status.success() {
            return Ok(false);
        }
        let current = std::fs::read(path).map_err(|e| e.to_string())?;
        Ok(current == output.stdout)
    }
}
fn git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("cannot run Git: {e}"))?;
    if !output.status.success() {
        return Err("cannot resolve Git baseline in the current repository".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "Git returned a non-UTF-8 path or commit".into())
}
