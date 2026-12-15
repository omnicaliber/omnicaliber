//! Guard CLI fix writes against changes since capture; see the CLI fix contract.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use omnicaliber_core::{
    execution::{
        fix::Stop,
        run::{FixHost, FixedFile},
        run_input::RunInput,
    },
    reporting::escape_line,
};
use same_file::Handle;

/// Writes the files that a run fixes, or prints their diffs.
pub(crate) struct Writer {
    dry_run: bool,
    /// The file that the run is fixing, as it was before the run read it.
    snapshot: Option<Snapshot>,
}

impl Writer {
    pub(crate) const fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            snapshot: None,
        }
    }
}

impl FixHost for Writer {
    fn before_read(&mut self, input: &RunInput) -> Result<(), String> {
        self.snapshot = None;
        if !self.dry_run {
            self.snapshot = Some(Snapshot::capture(path(input)?, input.display())?);
        }
        Ok(())
    }

    fn fixed(&mut self, input: &RunInput, file: FixedFile) -> Result<(), String> {
        let display = input.display();
        let shown = escape_line(display);
        if file.changed() {
            if let Some(snapshot) = self.snapshot.take() {
                snapshot.write(path(input)?, display, &file.original, &file.fixed)?;
                let plural = if file.passes == 1 { "" } else { "es" };
                eprintln!("fixed {shown} ({} pass{plural})", file.passes);
            } else {
                let diff = unified_diff(display, &file.original, &file.fixed);
                io::stdout()
                    .lock()
                    .write_all(diff.as_bytes())
                    .map_err(|error| format!("{display}: cannot print the diff: {error}"))?;
            }
        }
        warn_if_unfinished(&shown, &file);
        Ok(())
    }

    fn writes(&self) -> bool {
        !self.dry_run
    }
}

fn path(input: &RunInput) -> Result<&Path, String> {
    let path = input.path();
    path.ok_or_else(|| format!("{}: only a named file can be fixed", input.display()))
}

/// Convergence is the clean stop. After a cap or a cycle, fixes were still pending, so
/// warn instead of letting the findings that remain look like ones without a fix.
fn warn_if_unfinished(shown: &str, file: &FixedFile) {
    match file.stop {
        Stop::Converged => {}
        Stop::Incomplete => eprintln!("{shown}: stopped fixing because evaluation failed"),
        Stop::Capped => eprintln!(
            "{shown}: stopped fixing after {} passes (pass cap); some fixes may remain",
            file.passes
        ),
        Stop::Cycle => eprintln!(
            "{shown}: stopped fixing on a repeated state (conflicting fixes); some fixes may remain"
        ),
    }
}

#[derive(Debug)]
pub(crate) struct Snapshot {
    identity: Handle,
    original: String,
    permissions: fs::Permissions,
    modified: std::time::SystemTime,
}

impl Snapshot {
    /// Read the file at `path`, which errors call `display`.
    pub(crate) fn capture(path: &Path, display: &str) -> Result<Self, String> {
        Self::read(path).map_err(|error| failure(display, &error))
    }

    fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::other(
                "fix writeback requires a regular file, not a symlink",
            ));
        }
        let mut file = File::open(path)?;
        let opened = file.metadata()?;
        let permissions = opened.permissions();
        let modified = opened.modified()?;
        let mut original = String::new();
        file.read_to_string(&mut original)?;
        Ok(Self {
            identity: Handle::from_file(file)?,
            original,
            permissions,
            modified,
        })
    }

    pub(crate) fn write(
        self,
        path: &Path,
        display: &str,
        original: &str,
        fixed: &str,
    ) -> Result<(), String> {
        self.replace(path, original, fixed, |staged, destination| {
            staged
                .persist(destination)
                .map(|_| ())
                .map_err(|error| error.error)
        })
        .map_err(|error| failure(display, &error))
    }

    fn replace(
        self,
        path: &Path,
        original: &str,
        fixed: &str,
        persist: impl FnOnce(tempfile::NamedTempFile, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.original != original {
            return Err(io::Error::other("source changed during fix capture"));
        }
        if self.permissions.readonly() {
            return Err(io::Error::other("source is read-only"));
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        staged.write_all(fixed.as_bytes())?;
        staged.as_file().set_permissions(self.permissions.clone())?;
        staged.as_file().sync_all()?;
        let current = Self::read(path)?;
        if current.identity != self.identity
            || current.original != self.original
            || current.permissions != self.permissions
            || current.modified != self.modified
        {
            return Err(io::Error::other(
                "source changed or was replaced since fix capture",
            ));
        }
        // This check and rename are not a filesystem compare-and-swap. Writers
        // must remain quiescent through rename; the CLI contract states the race.
        persist(staged, path)
    }
}

fn failure(display: &str, error: &io::Error) -> String {
    format!(
        "{display}: cannot write fixed file: {error}; rerun fixes after saving and stopping other writers"
    )
}

/// A compact unified-style diff of a single fixed file, trimming the common
/// leading and trailing lines so only the changed region is shown. Lines are
/// split inclusive of their newline so a change confined to the trailing newline
/// still produces a visible hunk rather than an empty one.
pub(crate) fn unified_diff(path: &str, old: &str, new: &str) -> String {
    use std::fmt::Write as _;
    let before: Vec<&str> = old.split_inclusive('\n').collect();
    let after: Vec<&str> = new.split_inclusive('\n').collect();
    let mut prefix = 0;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len() - prefix
        && suffix < after.len() - prefix
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut diff = String::new();
    let _ = writeln!(diff, "--- a/{path}");
    let _ = writeln!(diff, "+++ b/{path}");
    let _ = writeln!(
        diff,
        "@@ -{},{} +{},{} @@",
        prefix + 1,
        before.len() - prefix - suffix,
        prefix + 1,
        after.len() - prefix - suffix,
    );
    // Each segment carries its own newline; a final segment without one (no
    // trailing newline in the file) gets one added so the prefix stays readable.
    let mut emit = |sign: char, line: &str| {
        if line.ends_with('\n') {
            let _ = write!(diff, "{sign}{line}");
        } else {
            let _ = writeln!(diff, "{sign}{line}");
        }
    };
    for line in &before[prefix..before.len() - suffix] {
        emit('-', line);
    }
    for line in &after[prefix..after.len() - suffix] {
        emit('+', line);
    }
    diff
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test assertions")]
    use super::*;

    #[test]
    fn changes_between_capture_and_write_are_preserved() -> Result<(), Box<dyn std::error::Error>> {
        for action in ["edit", "replace", "delete"] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("input.md");
            fs::write(&path, "original")?;
            let snapshot = Snapshot::capture(&path, "input.md")?;
            // Capture and write are separate steps so the interleaving needs no sleeps.
            match action {
                "edit" => fs::write(&path, "edited")?,
                "replace" => {
                    fs::remove_file(&path)?;
                    fs::write(&path, "original")?;
                }
                _ => fs::remove_file(&path)?,
            }
            let error = snapshot
                .write(&path, "input.md", "original", "fixed")
                .unwrap_err();
            assert!(error.contains("rerun fixes"), "{error}");
            match action {
                "edit" => assert_eq!(fs::read_to_string(&path)?, "edited"),
                "replace" => assert_eq!(fs::read_to_string(&path)?, "original"),
                _ => assert!(!path.exists()),
            }
        }
        Ok(())
    }

    #[test]
    fn mismatched_evaluation_source_is_not_written() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.md");
        fs::write(&path, "original")?;
        let snapshot = Snapshot::capture(&path, "input.md")?;
        assert!(
            snapshot
                .write(&path, "input.md", "another revision", "fixed")
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path)?, "original");
        Ok(())
    }

    #[test]
    fn replacement_failure_leaves_original_and_cleans_staging() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.md");
        fs::write(&path, "original")?;
        let snapshot = Snapshot::read(&path)?;
        let result = snapshot.replace(&path, "original", "fixed", |_, _| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected rename failure",
            ))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path)?, "original");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn success_replaces_file_and_preserves_permissions() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.md");
        fs::write(&path, "original")?;
        let snapshot = Snapshot::capture(&path, "input.md")?;
        let identity = Handle::from_path(&path)?;
        let permissions = fs::metadata(&path)?.permissions();
        snapshot.write(&path, "input.md", "original", "fixed")?;
        assert_eq!(fs::read_to_string(&path)?, "fixed");
        assert_ne!(identity, Handle::from_path(&path)?);
        assert_eq!(permissions, fs::metadata(&path)?.permissions());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_readonly_files_are_not_replaced() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.md");
        let link = dir.path().join("link.md");
        fs::write(&path, "original")?;
        let snapshot = Snapshot::capture(&path, "input.md")?;
        fs::rename(&path, &link)?;
        symlink(&link, &path)?;
        assert!(
            snapshot
                .write(&path, "input.md", "original", "fixed")
                .is_err()
        );
        assert_eq!(fs::read_to_string(&link)?, "original");
        fs::remove_file(&path)?;
        fs::rename(&link, &path)?;
        symlink(&path, &link)?;
        assert!(
            Snapshot::capture(&link, "link.md")
                .unwrap_err()
                .contains("symlink")
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444))?;
        assert!(
            Snapshot::capture(&path, "input.md")?
                .write(&path, "input.md", "original", "fixed")
                .unwrap_err()
                .contains("read-only")
        );
        assert_eq!(fs::read_to_string(&path)?, "original");
        Ok(())
    }

    #[test]
    fn diff_shows_a_trailing_newline_only_change() {
        // A fix that only removes the trailing newline still produces a visible
        // hunk rather than an empty one.
        let diff = unified_diff("f.md", "text\n", "text");
        assert!(diff.contains("-text\n"), "{diff}");
        assert!(diff.contains("+text\n"), "{diff}");
    }

    #[test]
    fn diff_trims_common_context_to_the_changed_line() {
        let diff = unified_diff("f.md", "keep\nutilise\nkeep\n", "keep\nuse\nkeep\n");
        assert!(diff.contains("-utilise\n"), "{diff}");
        assert!(diff.contains("+use\n"), "{diff}");
        assert!(
            !diff.contains("keep\nkeep"),
            "common lines should not repeat: {diff}"
        );
    }

    #[test]
    fn diff_handles_full_deletion_without_panicking() {
        let diff = unified_diff("f.md", "gone\n", "");
        assert!(diff.contains("-gone\n"), "{diff}");
    }
}
