//! What a run checks: a file, or standard input.
use std::path::{Path, PathBuf};

/// One input of a run. A host creates it once, where it resolves its arguments,
/// so later code never interprets a path or joins a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunInput {
    /// A file on disk, or an editor buffer that stands for one.
    File {
        /// Starting directory for checkout-relative inputs.
        base: PathBuf,
        /// Where the file is. Overrides and project rules match this path.
        absolute: PathBuf,
        /// The file's name in messages, as the user gave it.
        display: String,
        /// The file's name in reports and baselines.
        key: String,
    },
    /// Standard input. It has no path, so it gets only the base rules.
    Stdin {
        /// The input's name in messages and reports.
        display: String,
    },
}

impl RunInput {
    /// The file that `path` names from `base`, which must be absolute. Reports use
    /// the path as given.
    #[must_use]
    pub fn file(base: &Path, path: &Path) -> Self {
        let display = path.display().to_string();
        Self::File {
            base: base.to_owned(),
            absolute: base.join(path),
            key: display.clone(),
            display,
        }
    }

    /// Standard input.
    #[must_use]
    pub fn stdin() -> Self {
        Self::Stdin {
            display: "-".into(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn base(&self) -> Option<&Path> {
        match self {
            Self::File { base, .. } => Some(base),
            Self::Stdin { .. } => None,
        }
    }

    /// The absolute path that overrides and project rules use, or `None` for
    /// standard input.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::File { absolute, .. } => Some(absolute),
            Self::Stdin { .. } => None,
        }
    }

    /// The input's name in messages.
    #[must_use]
    pub fn display(&self) -> &str {
        match self {
            Self::File { display, .. } | Self::Stdin { display } => display,
        }
    }

    /// The input's name in reports and baselines.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::File { key, .. } => key,
            Self::Stdin { display } => display,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_resolve_against_the_base_and_keep_the_given_name() {
        let base = std::env::temp_dir();
        let outside = base.join("elsewhere/a.md");
        for (given, absolute) in [
            (Path::new("docs/a.md"), base.join("docs/a.md")),
            (Path::new("../a.md"), base.join("../a.md")),
            (outside.as_path(), outside.clone()),
            // Only a host's argument parser gives this name a meaning.
            (Path::new("-"), base.join("-")),
        ] {
            let input = RunInput::file(&base, given);
            assert_eq!(input.path(), Some(absolute.as_path()));
            assert_eq!(input.display(), given.display().to_string());
            assert_eq!(input.key(), input.display());
        }
    }

    #[test]
    fn standard_input_has_a_name_but_no_path() {
        let input = RunInput::stdin();
        assert_eq!(input.path(), None);
        assert_eq!((input.display(), input.key()), ("-", "-"));
    }
}
