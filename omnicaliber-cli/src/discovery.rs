//! Expand CLI input arguments into concrete files, kept separate from checking.
//!
//! A literal path passes through untouched and unfiltered, so an explicitly
//! named file is always checked even when an ignore file would exclude it,
//! matching ripgrep's rule that automatic filtering "only applies to files
//! searched as a result of recursive directory traversal" and Ruff's "files
//! passed directly are always analyzed". Directory and glob arguments are
//! traversed with ignore-file, hidden-file, and symlink handling, then filtered
//! to the formats the engine can lint. Glob syntax is the same `globset`
//! matcher used by path-scoped overrides; traversal and ignore semantics come
//! from the `ignore` crate (ripgrep's engine). See
//! `research/input-discovery-and-traversal.md`.
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

use globset::{GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use omnicaliber_core::config::compile_pattern;

/// Characters that make an argument a glob pattern rather than a literal path.
fn has_glob(token: &str) -> bool {
    token.contains(['*', '?', '[', '{'])
}

/// Whether a discovered path's extension is one the engine can lint.
fn is_lintable(path: &Path) -> bool {
    omnicaliber_core::formats::Format::from_path(path)
        .is_some_and(omnicaliber_core::formats::Format::cli_supported)
}

/// The leading metacharacter-free directory of a glob, used as the walk root so
/// traversal starts as deep as the pattern allows. `docs/**/*.md` walks `docs`;
/// `*.md` walks the current directory.
fn walk_root(pattern: &str) -> PathBuf {
    let mut root = PathBuf::new();
    for component in pattern.split('/') {
        if has_glob(component) {
            break;
        }
        root.push(component);
    }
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

/// Walk `root`, returning the lintable files that match `matcher` (every file
/// when `None`) in deterministic order. A per-entry traversal error skips that
/// entry and warns, so the rest of the walk still yields its files.
fn walk(
    root: &Path,
    matcher: Option<&GlobSet>,
    respect_ignore: bool,
    filter_extensions: bool,
) -> Vec<PathBuf> {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .follow_links(false)
        .git_ignore(respect_ignore)
        .git_global(respect_ignore)
        .git_exclude(respect_ignore)
        .ignore(respect_ignore)
        .parents(respect_ignore)
        .require_git(false);
    let mut found = Vec::new();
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
        if filter_extensions && !is_lintable(&path) {
            continue;
        }
        found.push(path);
    }
    found.sort();
    found
}

/// Expand input arguments into concrete file paths.
///
/// Classification per argument: `-` is stdin and passes through; an existing
/// directory is walked; an argument with a glob metacharacter that is not itself
/// an existing file is a glob; any other argument is a literal path kept
/// verbatim. An existing path therefore wins over glob interpretation, so a real
/// `file[1].md` stays reachable, and a missing literal passes through to a
/// per-file read error rather than aborting. A glob or directory that matches no
/// lintable file is an error, like `ESLint`'s default for an unmatched pattern.
/// Results preserve argument order, sort each expansion lexically, and drop
/// duplicate paths.
///
/// `respect_ignore` honors `.gitignore`/`.ignore`; `filter_extensions` keeps
/// only lintable extensions during discovery.
///
/// # Errors
/// Returns an error for a non-UTF-8 argument, an invalid glob, a traversal
/// failure, or a glob/directory that matches nothing.
pub(crate) fn resolve(
    files: &[PathBuf],
    respect_ignore: bool,
    filter_extensions: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut resolved = Vec::new();
    let mut seen = HashSet::new();
    for token in files {
        let text = token
            .to_str()
            .ok_or_else(|| format!("input paths must be UTF-8: {}", token.display()))?;
        if text == "-" {
            // Stdin passes through un-deduplicated so a repeated `-` still fails
            // the single-stdin check rather than silently collapsing to one.
            resolved.push(PathBuf::from("-"));
            continue;
        }
        let expansion = if token.is_dir() {
            let found = walk(token, None, respect_ignore, filter_extensions);
            if found.is_empty() {
                return Err(format!("no lintable files found in directory: {text}"));
            }
            found
        } else if has_glob(text) && !token.is_file() {
            let mut builder = GlobSetBuilder::new();
            builder.add(compile_pattern(text)?);
            let matcher = builder.build().map_err(|error| error.to_string())?;
            let found = walk(
                &walk_root(text),
                Some(&matcher),
                respect_ignore,
                filter_extensions,
            );
            if found.is_empty() {
                return Err(format!("no lintable files matched pattern: {text}"));
            }
            found
        } else {
            // A literal path, kept verbatim. An existing file wins even when its
            // name contains a glob metacharacter, so a real `file[1].md` is still
            // reachable; a missing path passes through to a per-file read error.
            vec![token.clone()]
        };
        for path in expansion {
            if seen.insert(path.clone()) {
                resolved.push(path);
            }
        }
    }
    Ok(resolved)
}
