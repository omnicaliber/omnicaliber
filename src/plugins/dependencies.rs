//! Declared implementation identities and filesystem invalidation scope.
use super::{Cancellation, Host, Worker};
use crate::formats::Format;
use std::{collections::BTreeSet, path::PathBuf};

impl Host {
    pub(crate) fn implementation_revision(
        &self,
        paths: &[PathBuf],
        selected: &[String],
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let mut files = BTreeSet::new();
        for path in paths {
            for id in self.effective(path, selected)?.keys() {
                let prose = if id.starts_with("omnicaliber/") {
                    true
                } else {
                    files.extend(self.owner(&self.rules, id)?.implementation_files()?);
                    self.rule_definition(id)?.requires == ["prose"]
                };
                if prose {
                    files.extend(self.adapter_implementation_files(path)?);
                }
            }
        }
        fingerprint(files, &self.root, cancellation, &self.digests)
    }
    pub(crate) fn input_implementation_revision(
        &self,
        path: &std::path::Path,
        capability: &str,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let files = if matches!(
            capability,
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1"
        ) {
            let selection = self
                .policy
                .code_extractor
                .as_ref()
                .ok_or("missing dependency extractor")?;
            self.owner(&self.adapters, &selection.id)?
                .implementation_files()?
        } else if capability == "omnicaliber/code-comments@1" {
            self.adapter_implementation_files(path)?
        } else if capability == "omnicaliber/mapped-prose@1" {
            let format = self.format(path)?;
            let key = Format::from_extension(&format)
                .and_then(Format::extractor_key)
                .unwrap_or(&format);
            self.policy
                .prose_extractors
                .get(key)
                .map(|extractor| self.root.join(&extractor.command))
                .into_iter()
                .collect()
        } else {
            BTreeSet::new()
        };
        fingerprint(files, &self.root, cancellation, &self.digests)
    }
    fn adapter_implementation_files(
        &self,
        path: &std::path::Path,
    ) -> Result<BTreeSet<PathBuf>, String> {
        let suffix = path
            .extension()
            .and_then(|suffix| suffix.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match self.policy.formats.get(&suffix) {
            Some(selection) => self
                .owner(&self.adapters, &selection.id)?
                .implementation_files(),
            None => Ok(BTreeSet::new()),
        }
    }
    /// Files and directories that can invalidate a declared worker evaluation.
    /// Watch parents recursively to observe replacement, missing inputs, and membership.
    /// Trusted workers' undeclared external effects require a separate refresh policy.
    #[must_use]
    pub fn watch_paths(&self) -> Vec<PathBuf> {
        let mut paths = BTreeSet::new();
        paths.extend(
            self.policy
                .prose_extractors
                .values()
                .map(|extractor| self.root.join(&extractor.command)),
        );
        paths.insert(self.root.clone());
        paths.extend(
            self.policy
                .sources
                .values()
                .map(|path| self.root.join(path)),
        );
        paths.extend(
            self.policy
                .plugins
                .iter()
                .map(|pin| self.root.join(&pin.manifest)),
        );
        paths.extend(self.workers.values().map(|worker| worker.directory.clone()));
        for worker in self.workers.values() {
            if let Ok((executable, arguments)) = worker.command() {
                paths.insert(executable);
                paths.extend(
                    arguments
                        .iter()
                        .map(PathBuf::from)
                        .filter(|path| path.is_file() || path.is_dir()),
                );
            }
        }
        // Observe the target as well as the logical path when a dependency is a symlink.
        let targets: Vec<_> = paths
            .iter()
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect();
        paths.extend(targets);
        paths.into_iter().collect()
    }
}

fn fingerprint(
    files: BTreeSet<PathBuf>,
    root: &std::path::Path,
    cancellation: &Cancellation,
    digests: &super::digests::Digests,
) -> Result<String, String> {
    let identities: Vec<_> = files
        .into_iter()
        .map(|path| {
            let identity = digests.digest(&path, cancellation).map_err(|error| {
                format!("cannot identify implementation {}: {error}", path.display())
            })?;
            let logical = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            Ok((logical, identity))
        })
        .collect::<Result<_, String>>()?;
    Ok(
        crate::artifacts::evidence::Snapshot::new(format!("{identities:?}").as_bytes())
            .digest()
            .into(),
    )
}

impl Worker {
    fn implementation_files(&self) -> Result<BTreeSet<PathBuf>, String> {
        let (executable, arguments) = self.command()?;
        let mut files = BTreeSet::from([executable]);
        files.extend(
            arguments
                .iter()
                .map(PathBuf::from)
                .filter(|path| path.is_file()),
        );
        Ok(files)
    }

    pub(super) fn command(&self) -> Result<(PathBuf, Vec<String>), String> {
        let command = &self.manifest.command;
        if command.is_empty() {
            return Err("live-page provider requires the browser host".into());
        }
        let executable = if command[0].contains('/') || command[0].contains('\\') {
            self.directory.join(&command[0])
        } else {
            std::env::var_os("PATH")
                .and_then(|path| resolve_on_path(&command[0], &path))
                .ok_or_else(|| format!("executable {:?} not found on PATH", command[0]))?
        };
        let executable = std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(executable);
        let arguments = command[1..]
            .iter()
            .map(|argument| {
                argument.strip_prefix("./").map_or_else(
                    || argument.clone(),
                    |path| self.directory.join(path).to_string_lossy().into_owned(),
                )
            })
            .collect();
        Ok((executable, arguments))
    }
}

fn resolve_on_path(name: &str, search: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(search)
        .flat_map(|directory| executable_candidates(directory.join(name)))
        .find(|path| executable_file(path))
}

fn executable_candidates(path: PathBuf) -> Vec<PathBuf> {
    #[cfg(windows)]
    if path.extension().is_none() {
        return std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(|extension| path.with_extension(extension.trim_start_matches('.')))
            .collect();
    }
    vec![path]
}

fn executable_file(path: &std::path::Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && has_execute_bit(&metadata))
}

#[cfg(unix)]
fn has_execute_bit(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_execute_bit(_metadata: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    #[test]
    fn implementation_fingerprints_observe_run_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("worker");
        std::fs::write(&path, "implementation").unwrap();
        let cancellation = Cancellation::default();
        cancellation.cancel();
        assert!(
            fingerprint(
                BTreeSet::from([path]),
                root.path(),
                &cancellation,
                &super::super::digests::Digests::default()
            )
            .unwrap_err()
            .contains("cancelled")
        );
    }
    #[cfg(unix)]
    #[test]
    fn nonexecutable_path_shadow_is_skipped() {
        use std::os::unix::fs::PermissionsExt as _;
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        for (root, mode) in [(first.path(), 0o600), (second.path(), 0o700)] {
            let executable = root.join("worker");
            std::fs::write(&executable, "executable").unwrap();
            std::fs::set_permissions(executable, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let search = std::env::join_paths([first.path(), second.path()]).unwrap();
        assert_eq!(
            resolve_on_path("worker", &search),
            Some(second.path().join("worker"))
        );
    }
    #[test]
    fn operand_resolution_matches_the_executed_command() {
        let worker = Worker {
            directory: PathBuf::from("/manifest"),
            manifest: serde_json::from_value(serde_json::json!({"id":"fixture","version":"1.0.0","protocol":1,"command":["/bin/example","./local.py","other.py","scripts/run.py","--endpoint=https://example.test"]})).unwrap(),
        };
        let (_, arguments) = worker.command().unwrap();
        assert_eq!(
            arguments[0],
            worker.directory.join("local.py").to_string_lossy()
        );
        assert_eq!(
            &arguments[1..],
            [
                "other.py",
                "scripts/run.py",
                "--endpoint=https://example.test"
            ]
        );
    }
}
