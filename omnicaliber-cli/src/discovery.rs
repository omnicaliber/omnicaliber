//! Expand CLI input arguments into concrete files, kept separate from checking.
//!
//! A literal path passes through untouched and unfiltered, so an explicitly
//! named file is always checked even when an ignore file would exclude it,
//! matching ripgrep's rule that automatic filtering "only applies to files
//! searched as a result of recursive directory traversal" and Ruff's "files
//! passed directly are always analyzed". `--force-exclude` applies the
//! configuration's `exclude` to them too. Directory and glob arguments are
//! traversed with ignore-file and symlink handling, without version-control
//! metadata, then filtered to the formats the engine can lint and by the
//! configuration's `exclude`. Glob syntax is the same `globset` matcher used by
//! path-scoped overrides; traversal and ignore semantics come from the `ignore`
//! crate (ripgrep's engine). See `research/input-discovery-and-traversal.md`.
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use globset::{GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use omnicaliber_core::{
    config::{Exclusions, VERSION_CONTROL, compile_pattern},
    execution::run_input::RunInput,
    formats::Format,
};

/// What directory and glob traversal leaves out. Literal paths skip all of it,
/// except `exclusions` under `force_exclude`.
pub(crate) struct Filters<'a> {
    /// Honor `.gitignore` and `.ignore`.
    pub respect_ignore: bool,
    /// Whether the command can read a file, judged by its path.
    pub accepts: &'a dyn Fn(&Path) -> bool,
    /// Skip files the configuration excludes.
    pub exclusions: &'a Exclusions,
    /// Apply `exclusions` to literal paths too.
    pub force_exclude: bool,
    /// Canonical paths of the run's baseline files, which hold its results.
    pub baselines: &'a [PathBuf],
    /// Whether a directory or glob without a lintable file still has something to
    /// check, because it reaches a file that a file-set rule reads.
    pub reaches_set: &'a dyn Fn(&Path) -> Result<bool, String>,
}

impl Filters<'_> {
    /// Whether `path` is a baseline that this run reads or writes.
    fn is_baseline(&self, path: &Path) -> bool {
        self.baselines.iter().any(|baseline| {
            baseline.file_name() == path.file_name()
                && path.canonicalize().is_ok_and(|path| path == *baseline)
        })
    }
}

/// Characters that make an argument a glob pattern rather than a literal path.
fn has_glob(token: &str) -> bool {
    token.contains(['*', '?', '[', '{'])
}

/// Whether `check` picks up a discovered file: its extension must be one that the
/// engine discovers, or one of the `configured` ones. `--format` doesn't widen
/// this, because a model rule could then send a file such as `.env` to a provider.
pub(crate) fn lintable<'a>(configured: impl Iterator<Item = &'a str>) -> impl Fn(&Path) -> bool {
    let configured: Vec<&str> = configured.collect();
    move |path| {
        Format::from_path(path).is_some_and(Format::discovered)
            || path
                .extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|extension| {
                    configured
                        .iter()
                        .any(|known| known.eq_ignore_ascii_case(extension))
                })
    }
}

/// The leading components of a glob that have no metacharacters.
pub(crate) fn literal_prefix(pattern: &str) -> PathBuf {
    pattern
        .split('/')
        .take_while(|component| !has_glob(component))
        .collect()
}

/// The leading metacharacter-free directory of a glob, used as the walk root so
/// traversal starts as deep as the pattern allows. `docs/**/*.md` walks `docs`;
/// `*.md` walks the current directory.
fn walk_root(pattern: &str) -> PathBuf {
    let root = literal_prefix(pattern);
    if root.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        root
    }
}

/// Drop `.` components so a path walked from root `.` matches a glob written
/// relative to the current directory.
fn relative(path: &Path) -> PathBuf {
    path.components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect()
}

/// Whether any argument is a directory or glob that needs traversal.
pub(crate) fn traverses(files: &[PathBuf]) -> bool {
    files
        .iter()
        .any(|token| token.is_dir() || (token.to_str().is_some_and(has_glob) && !token.is_file()))
}

/// Explains an empty match that the configuration may have caused.
const fn excluded_note(excluded: bool) -> &'static str {
    if excluded {
        " (`exclude` in the configuration skipped some paths)"
    } else {
        ""
    }
}

/// Walk `root`, returning the lintable files that match `matcher` (every file
/// when `None`) in deterministic order, and whether the configuration excluded
/// anything. A per-entry traversal error skips that entry and warns, so the
/// rest of the walk still yields its files.
fn walk(
    root: &Path,
    matcher: Option<&GlobSet>,
    filters: &Filters<'_>,
    cwd: &Path,
) -> (Vec<PathBuf>, bool) {
    // The filter below does not see the root itself.
    if filters.exclusions.excludes_directory(&cwd.join(root)) {
        return (Vec::new(), true);
    }
    let respect_ignore = filters.respect_ignore;
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .follow_links(false)
        .git_ignore(respect_ignore)
        .git_global(respect_ignore)
        .git_exclude(respect_ignore)
        .ignore(respect_ignore)
        .parents(respect_ignore)
        .require_git(false);
    // Skip an excluded directory without reading it. Filtering its files
    // afterwards would give the same result but walk the whole tree first.
    let pruned = Arc::new(AtomicBool::new(false));
    builder.filter_entry({
        let (exclusions, cwd, pruned) = (
            filters.exclusions.clone(),
            cwd.to_path_buf(),
            Arc::clone(&pruned),
        );
        move |entry| {
            if VERSION_CONTROL
                .iter()
                .any(|name| entry.file_name() == *name)
            {
                return false;
            }
            let skip = entry.file_type().is_some_and(|kind| kind.is_dir())
                && exclusions.excludes_directory(&cwd.join(entry.path()));
            if skip {
                pruned.store(true, Ordering::Relaxed);
            }
            !skip
        }
    });
    let mut found = Vec::new();
    let mut excluded = false;
    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            // A traversal error, such as an unreadable subdirectory, skips that
            // entry but still lets the rest of the walk be checked, matching the
            // per-file read-error contract and ripgrep's behavior.
            Err(error) => {
                eprintln!("{error}");
                continue;
            }
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = relative(entry.path());
        if matcher.is_some_and(|set| !set.is_match(&path)) {
            continue;
        }
        if !(filters.accepts)(&path) || filters.is_baseline(&path) {
            continue;
        }
        if filters.exclusions.excludes_file(&cwd.join(&path)) {
            excluded = true;
            continue;
        }
        found.push(path);
    }
    found.sort();
    (found, excluded || pruned.load(Ordering::Relaxed))
}

/// Expand input arguments, given from `cwd`, into concrete inputs.
///
/// Classification per argument: standard input passes through; an existing
/// directory is walked; an argument with a glob metacharacter that is not itself
/// an existing file is a glob; any other argument is a literal path kept
/// verbatim. An existing path therefore wins over glob interpretation, so a real
/// `file[1].md` stays reachable, and a missing literal passes through to a
/// per-file read error rather than aborting. A glob or directory that matches no
/// lintable file is an error, like `ESLint`'s default for an unmatched pattern.
/// Results preserve argument order, sort each expansion lexically, and drop
/// duplicate paths. They are empty when `force_exclude` skipped every argument,
/// which is not an error because a hook can't choose which files it is given, or
/// when only a file-set rule reads what the arguments reach.
///
/// # Errors
/// Returns an error for a non-UTF-8 argument, an invalid glob, a traversal
/// failure, or a glob/directory that matches nothing.
pub(crate) fn resolve(
    files: &[PathBuf],
    filters: &Filters<'_>,
    cwd: &Path,
) -> Result<Vec<RunInput>, String> {
    let mut resolved = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = HashSet::new();
    for token in files {
        let text = token
            .to_str()
            .ok_or_else(|| format!("input paths must be UTF-8: {}", token.display()))?;
        if crate::inputs::is_stdin(token) {
            // Stdin passes through un-deduplicated so a repeated `-` still fails
            // the single-stdin check rather than silently collapsing to one.
            resolved.push(RunInput::stdin());
            continue;
        }
        let expansion = if token.is_dir() {
            let (found, excluded) = walk(token, None, filters, cwd);
            if found.is_empty() && !(filters.reaches_set)(token)? {
                return Err(format!(
                    "no lintable files found in directory: {text}{}",
                    excluded_note(excluded)
                ));
            }
            found
        } else if has_glob(text) && !token.is_file() {
            let mut builder = GlobSetBuilder::new();
            builder.add(compile_pattern(text)?);
            let matcher = builder.build().map_err(|error| error.to_string())?;
            let (found, excluded) = walk(&walk_root(text), Some(&matcher), filters, cwd);
            if found.is_empty() && !(filters.reaches_set)(token)? {
                return Err(format!(
                    "no lintable files matched pattern: {text}{}",
                    excluded_note(excluded)
                ));
            }
            found
        } else if filters.force_exclude && filters.exclusions.excludes_file(&cwd.join(token)) {
            skipped.insert(token);
            continue;
        } else {
            // A literal path, kept verbatim. An existing file wins even when its
            // name contains a glob metacharacter, so a real `file[1].md` is still
            // reachable; a missing path passes through to a per-file read error.
            vec![token.clone()]
        };
        for path in expansion {
            let input = RunInput::file(cwd, &path);
            if seen.insert(path) {
                resolved.push(input);
            }
        }
    }
    if !skipped.is_empty() {
        let rest = if resolved.is_empty() {
            "; no files to check"
        } else {
            ""
        };
        eprintln!(
            "`exclude` in the configuration skipped {} named file{}{rest}",
            skipped.len(),
            if skipped.len() == 1 { "" } else { "s" },
        );
    }
    Ok(resolved)
}
