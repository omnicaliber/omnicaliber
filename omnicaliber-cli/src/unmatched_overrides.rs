//! Report overrides whose `files` patterns select none of a whole-project run.
//!
//! Renaming a directory can otherwise turn off its rules while the check keeps
//! passing. Only a run over the whole project is evidence of that: a hook or an
//! editor names a few files and normally leaves overrides unmatched.
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use globset::GlobMatcher;
use ignore::WalkBuilder;
use omnicaliber_core::config::{ScopedConfig, compile_pattern};

use crate::discovery::literal_prefix;

/// Whether an input is a directory that contains the configuration's directory.
pub(crate) fn covers_project(inputs: &[PathBuf], root: &Path) -> bool {
    root.canonicalize().is_ok_and(|root| {
        inputs.iter().any(|input| {
            input.is_dir()
                && input
                    .canonicalize()
                    .is_ok_and(|input| root.starts_with(input))
        })
    })
}

/// One line for each override with a pattern that selects none of `files`. The
/// inputs that gave `files` must satisfy [`covers_project`].
pub(crate) fn report(config: &ScopedConfig, files: &[PathBuf], cwd: &Path) -> Vec<String> {
    // Stdin has no path, so overrides never apply to it.
    let absolute: Vec<PathBuf> = files
        .iter()
        .filter(|path| path.as_os_str() != "-")
        .map(|path| cwd.join(path))
        .collect();
    let overrides = config.unmatched_overrides(absolute.iter().map(PathBuf::as_path));
    let mut searches: Vec<Search> = overrides
        .iter()
        .flat_map(|entry| &entry.patterns)
        .filter(|pattern| !pattern.excluded)
        .filter_map(|pattern| Search::new(&pattern.pattern))
        .collect();
    search(config.root(), &mut searches);
    overrides
        .iter()
        .map(|entry| {
            let patterns: Vec<String> = entry
                .patterns
                .iter()
                .map(|unmatched| {
                    let pattern = &unmatched.pattern;
                    if unmatched.excluded {
                        return format!(
                            "{pattern:?} matches no checked file that the override's `exclude` leaves in"
                        );
                    }
                    let outcome = searches
                        .iter()
                        .find(|search| search.pattern == *pattern)
                        .map_or(&Outcome::Unknown, |search| &search.outcome);
                    match outcome {
                        Outcome::Absent => format!("{pattern:?} matches no file"),
                        Outcome::Found(path) => format!(
                            "{pattern:?} matches only files that this run skips, such as {}",
                            // Patterns use `/` on every platform.
                            path.display().to_string().replace(MAIN_SEPARATOR, "/")
                        ),
                        Outcome::Unknown => format!("{pattern:?} matches no checked file"),
                    }
                })
                .collect();
            let effect = if entry.applies {
                "has unmatched patterns"
            } else {
                "applies to no checked file"
            };
            format!(
                "overrides[{}] {effect}: {}",
                entry.index,
                patterns.join("; ")
            )
        })
        .collect()
}

/// What a search of the disk found for one pattern.
enum Outcome {
    Absent,
    /// A file that matches, relative to the configuration's directory.
    Found(PathBuf),
    /// Part of the tree that could hold a match was not searched.
    Unknown,
}

struct Search {
    pattern: String,
    prefix: PathBuf,
    matcher: GlobMatcher,
    outcome: Outcome,
}

impl Search {
    fn new(pattern: &str) -> Option<Self> {
        let prefix = literal_prefix(pattern);
        Some(Self {
            pattern: pattern.to_owned(),
            matcher: compile_pattern(pattern).ok()?.compile_matcher(),
            // The search leaves out `.git`.
            outcome: if prefix.starts_with(".git") {
                Outcome::Unknown
            } else {
                Outcome::Absent
            },
            prefix,
        })
    }
}

/// Whether a file below `directory` could start with `prefix`.
fn may_contain(directory: &Path, prefix: &Path) -> bool {
    directory.starts_with(prefix) || prefix.starts_with(directory)
}

/// Look for a file that matches each pattern, including the files that discovery
/// skips. The walk starts at `root`, not at a pattern's prefix, so that a
/// case-insensitive file system can't match `Docs/**` to `docs`.
fn search(root: &Path, searches: &mut [Search]) {
    if searches.is_empty() {
        return;
    }
    let prefixes: Vec<PathBuf> = searches
        .iter()
        .map(|search| search.prefix.clone())
        .collect();
    let base = root.to_path_buf();
    let walk = WalkBuilder::new(root)
        .standard_filters(false)
        .follow_links(false)
        .sort_by_file_name(std::ffi::OsStr::cmp)
        .filter_entry(move |entry| {
            let Ok(path) = entry.path().strip_prefix(&base) else {
                return true;
            };
            !entry.file_type().is_some_and(|kind| kind.is_dir())
                || entry.file_name() != ".git"
                    && prefixes.iter().any(|prefix| may_contain(path, prefix))
        })
        .build();
    for entry in walk {
        let mut open = searches
            .iter_mut()
            .filter(|search| !matches!(search.outcome, Outcome::Found(_)))
            .peekable();
        if open.peek().is_none() {
            return;
        }
        let Ok(entry) = entry else {
            open.for_each(|search| search.outcome = Outcome::Unknown);
            continue;
        };
        let Ok(path) = entry.path().strip_prefix(root) else {
            continue;
        };
        // The walk enters `root` even when it is a link. `is_dir` follows the
        // link, unlike `file_type`.
        let linked_directory =
            entry.depth() > 0 && entry.path_is_symlink() && entry.path().is_dir();
        for search in open {
            if linked_directory {
                if may_contain(path, &search.prefix) {
                    search.outcome = Outcome::Unknown;
                }
            } else if !entry.file_type().is_some_and(|kind| kind.is_dir())
                && search.matcher.is_match(path)
            {
                search.outcome = Outcome::Found(path.to_path_buf());
            }
        }
    }
}
