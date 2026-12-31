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
    collections::{HashMap, HashSet, hash_map::Entry},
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
    execution::{
        run_input::RunInput,
        run_results::{Condition, Notification, NotificationLevel},
    },
    formats::Format,
};

/// What directory and glob traversal leaves out. Literal paths skip all of it,
/// except `exclusions` under `force_exclude`.
pub(crate) struct Filters<'a> {
    /// A file list never requests traversal, even if a file disappears.
    pub literal_only: bool,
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

fn list_key(mut name: &str) -> &str {
    // Stop before stripping "./" would turn ".//a" into "/a" or expose a drive prefix.
    while let Some(rest) = name.strip_prefix("./")
        && matches!(
            Path::new(rest).components().next(),
            Some(Component::CurDir | Component::Normal(_) | Component::ParentDir)
        )
    {
        name = rest;
    }
    name
}

/// Read a UTF-8 file list without interpreting options, quotes or patterns.
///
/// # Errors
/// Reject unreadable lists, empty records and inputs other than named files.
pub(crate) fn read_list(
    source: &Path,
    null: bool,
    notes: &mut Vec<Notification>,
) -> Result<Vec<PathBuf>, String> {
    let text = if crate::inputs::is_stdin(source) {
        std::io::read_to_string(std::io::stdin().lock())
    } else {
        std::fs::read_to_string(source)
    }
    .map_err(|error| format!("--files-from {}: {error}", source.display()))?;
    let names: Box<dyn Iterator<Item = &str>> = if null {
        Box::new(text.split_terminator('\0'))
    } else {
        Box::new(text.lines())
    };
    let mut files = Vec::new();
    let mut first = HashMap::new();
    for (index, name) in names.enumerate() {
        let path = Path::new(name);
        if name.is_empty() || name.contains('\0') || crate::inputs::is_stdin(path) {
            return Err(format!(
                "--files-from entry {}: expected a file path, got {name:?}",
                index + 1
            ));
        }
        match first.entry(list_key(name)) {
            Entry::Vacant(entry) => {
                entry.insert(Some(name));
            }
            Entry::Occupied(mut entry) => {
                if let Some(original) = *entry.get()
                    && original != name
                {
                    entry.insert(None);
                    notes.push(Notification {
                        level: NotificationLevel::Warning,
                        message: format!(
                            "warning: --files-from lists both {original:?} and {name:?}. Keeping {original:?}."
                        ),
                        condition: Condition::RedundantPath {
                            path: original.into(),
                            alternate: name.into(),
                        },
                    });
                }
                continue;
            }
        }
        if path.metadata().is_ok_and(|metadata| !metadata.is_file()) {
            return Err(format!("--files-from: {name:?} is not a regular file"));
        }
        // Leave read failures to the per-file report so other findings survive.
        files.push(path.to_owned());
    }
    if files.is_empty() {
        return Err(format!(
            "--files-from {}: empty file list",
            source.display()
        ));
    }
    Ok(files)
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

#[derive(Default)]
pub(crate) struct Walk {
    pub found: Vec<PathBuf>,
    excluded: bool,
    links: Vec<PathBuf>,
    pub errors: Vec<String>,
}

pub(crate) struct Discovery {
    pub inputs: Vec<RunInput>,
    pub links: Vec<PathBuf>,
    pub errors: Vec<String>,
}

// Disabling repository detection also lets Git ignores cross checkout
// boundaries. Only disable it for walks that start outside Git.
fn inside_worktree(root: &Path) -> Result<bool, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("{}: {error}", root.display()))?;
    for directory in root.ancestors() {
        let marker = directory.join(".git");
        match marker.symlink_metadata() {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", marker.display())),
        }
    }
    Ok(false)
}

fn directory_builder(root: &Path, respect_ignore: bool) -> Result<WalkBuilder, String> {
    let require_git = respect_ignore && inside_worktree(root)?;
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .follow_links(false)
        .git_ignore(respect_ignore)
        .git_global(respect_ignore)
        .git_exclude(respect_ignore)
        .ignore(respect_ignore)
        .parents(respect_ignore)
        .require_git(require_git);
    Ok(builder)
}

/// Walk `root`, returning the lintable files that match `matcher` (every file
/// when `None`) in deterministic order, and whether the configuration excluded
/// anything. Keep traversal errors alongside the files we can check.
pub(crate) fn walk(
    root: &Path,
    matcher: Option<&GlobSet>,
    filters: &Filters<'_>,
    cwd: &Path,
) -> Walk {
    let mut result = Walk::default();
    // The filter below does not see the root itself.
    if filters.exclusions.excludes_directory(&cwd.join(root)) {
        result.excluded = true;
        return result;
    }
    let mut builder = match directory_builder(root, filters.respect_ignore) {
        Ok(builder) => builder,
        Err(error) => {
            result.errors.push(crate::escape_lines(&error));
            return result;
        }
    };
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
    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                result
                    .errors
                    .push(omnicaliber_core::reporting::escape_line(&error.to_string()));
                continue;
            }
        };
        if let Some(error) = entry.error() {
            result.errors.push(error.to_string());
        }
        if !entry
            .file_type()
            .is_some_and(|kind| kind.is_file() || kind.is_symlink())
        {
            continue;
        }
        let path = relative(entry.path());
        if matcher.is_some_and(|set| !set.is_match(&path)) {
            continue;
        }
        let link = entry.path_is_symlink();
        if (!link && !(filters.accepts)(&path)) || filters.is_baseline(&path) {
            continue;
        }
        if filters.exclusions.excludes_file(&cwd.join(&path)) {
            result.excluded = true;
            continue;
        }
        if link {
            result.links.push(path);
        } else {
            result.found.push(path);
        }
    }
    result.found.sort();
    result.excluded |= pruned.load(Ordering::Relaxed);
    result
}

pub(crate) struct DirectoryPair {
    pub paths: [PathBuf; 2],
    pub active: [bool; 2],
    pub discover: bool,
    pub index: usize,
    pub required: bool,
}

impl DirectoryPair {
    fn triggers(&self) -> impl Iterator<Item = &PathBuf> {
        self.paths
            .iter()
            .zip(self.active)
            .filter_map(|(path, active)| active.then_some(path))
    }
}

fn check_required_pairs(
    base: &Path,
    filters: &Filters<'_>,
    pairs: &[DirectoryPair],
    present: &HashSet<PathBuf>,
    links: &[PathBuf],
    result: &mut Walk,
) -> Result<(), String> {
    let mut matchers = directory_builder(base, filters.respect_ignore)?.build_matchers();
    let Some(matcher) = matchers.first_mut() else {
        return Err("cannot determine directory ignore rules".into());
    };
    for pair in pairs.iter().filter(|pair| pair.discover && pair.required) {
        let in_scope = |path: &PathBuf| {
            let Ok(relative) = path.strip_prefix(base) else {
                return false;
            };
            !filters.exclusions.excludes_file(path)
                && !relative
                    .iter()
                    .any(|part| VERSION_CONTROL.iter().any(|name| part == *name))
                && !links.iter().any(|link| path.starts_with(link))
                && !matcher.matched(relative, false).is_ignore()
                && !filters.is_baseline(path)
        };
        if pair.paths.iter().all(in_scope) {
            for (side, path) in ["left", "right"].into_iter().zip(&pair.paths) {
                if !present.contains(path) {
                    result.errors.push(format!(
                        "omnicaliber/name-sets comparisons[{}].{side}.file {}: missing required regular file",
                        pair.index, crate::escape_lines(&path.display().to_string())
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn walk_directory(
    root: &Path,
    filters: &Filters<'_>,
    cwd: &Path,
    pairs: &[DirectoryPair],
    check_required: bool,
) -> Walk {
    if !pairs.iter().any(|pair| pair.discover) {
        return walk(root, None, filters, cwd);
    }
    let base = match root.canonicalize() {
        Ok(base) => base,
        Err(error) => {
            return Walk {
                errors: vec![format!("{}: {error}", root.display())],
                ..Walk::default()
            };
        }
    };
    let prefix = relative(root);
    let absolute = |path: &Path| base.join(path.strip_prefix(&prefix).unwrap_or(path));
    let candidates: HashSet<_> = pairs.iter().flat_map(|pair| &pair.paths).collect();
    let include = |path: &Path| (filters.accepts)(path) || candidates.contains(&absolute(path));
    let mut result = walk(
        root,
        None,
        &Filters {
            accepts: &include,
            ..*filters
        },
        cwd,
    );
    // Require both entries to survive the same walk before opening either one.
    let present: HashSet<_> = result
        .found
        .iter()
        .map(|path| absolute(path))
        .filter(|path| candidates.contains(path))
        .collect();
    let links = result
        .links
        .iter()
        .map(|path| absolute(path))
        .collect::<Vec<_>>();
    if check_required
        && let Err(error) =
            check_required_pairs(&base, filters, pairs, &present, &links, &mut result)
    {
        result.errors.push(crate::escape_lines(&error));
    }
    // Checking a shared path starts every comparison that names it.
    // Prefer its peer when a second comparison did not survive the walk.
    let complete = |pair: &DirectoryPair| pair.paths.iter().all(|path| present.contains(path));
    let blocked: HashSet<_> = pairs
        .iter()
        .filter(|pair| !complete(pair))
        .flat_map(DirectoryPair::triggers)
        .collect();
    let mut triggers = HashSet::new();
    for pair in pairs.iter().filter(|pair| pair.discover && complete(pair)) {
        let mut eligible = pair
            .triggers()
            .filter(|path| !blocked.contains(path))
            .peekable();
        if eligible.peek().is_none() {
            result.errors.push(format!(
                "cannot start name-sets comparison between {} and {} without reading a peer outside this directory scan",
                crate::escape_lines(&pair.paths[0].display().to_string()),
                crate::escape_lines(&pair.paths[1].display().to_string())
            ));
        }
        triggers.extend(eligible);
    }
    result
        .found
        .retain(|path| (filters.accepts)(path) || triggers.contains(&absolute(path)));
    result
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
/// Returns an error for a non-UTF-8 argument, an invalid glob, or an unmatched
/// argument when there are no discovery notifications.
pub(crate) fn resolve(
    files: &[PathBuf],
    filters: &Filters<'_>,
    cwd: &Path,
) -> Result<Discovery, String> {
    resolve_with_pairs(files, filters, cwd, &[])
}

pub(crate) fn resolve_with_pairs(
    files: &[PathBuf],
    filters: &Filters<'_>,
    cwd: &Path,
    pairs: &[DirectoryPair],
) -> Result<Discovery, String> {
    let mut errors = Vec::new();
    let mut unmatched = Vec::new();
    let mut links = Vec::new();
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
        let directory = token.is_dir();
        let expansion = if !filters.literal_only
            && (directory || (has_glob(text) && !token.is_file()))
        {
            let (walked, empty) = if directory {
                (
                    walk_directory(token, filters, cwd, pairs, true),
                    "no lintable files found in directory",
                )
            } else {
                let mut builder = GlobSetBuilder::new();
                builder.add(compile_pattern(text)?);
                let matcher = builder.build().map_err(|error| error.to_string())?;
                (
                    walk(&walk_root(text), Some(&matcher), filters, cwd),
                    "no lintable files matched pattern",
                )
            };
            if walked.found.is_empty() && walked.errors.is_empty() && !(filters.reaches_set)(token)?
            {
                unmatched.push(omnicaliber_core::reporting::escape_line(&format!(
                    "{empty}: {text}{}",
                    excluded_note(walked.excluded)
                )));
            }
            links.extend(walked.links);
            errors.extend(walked.errors);
            walked.found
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
    // Keep traversal errors and skipped links visible in the report.
    if errors.is_empty() && links.is_empty() && !unmatched.is_empty() {
        return Err(unmatched.join("\n"));
    }
    errors.extend(unmatched);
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
    filter_links(&mut links, &resolved, cwd);
    errors.sort();
    errors.dedup();
    Ok(Discovery {
        inputs: resolved,
        links,
        errors,
    })
}

impl Discovery {
    /// Include inventory diagnostics without expanding the evaluation list.
    pub(crate) fn add_inventory(&mut self, walk: Walk, cwd: &Path) -> Vec<PathBuf> {
        self.errors.extend(
            walk.errors
                .into_iter()
                .map(|error| format!("Incomplete override inventory: {error}")),
        );
        self.links.extend(walk.links.into_iter().map(|path| {
            path.strip_prefix(cwd)
                .map_or_else(|_| path.clone(), Path::to_owned)
        }));
        filter_links(&mut self.links, &self.inputs, cwd);
        walk.found.into_iter().map(|path| cwd.join(path)).collect()
    }
}

// A literal argument can select a link that a different argument skipped.
fn filter_links(links: &mut Vec<PathBuf>, inputs: &[RunInput], cwd: &Path) {
    if !links.is_empty() {
        let mut seen: HashSet<_> = inputs
            .iter()
            .filter_map(RunInput::path)
            .map(Path::to_owned)
            .collect();
        links.retain(|path| seen.insert(cwd.join(path)));
        links.sort();
    }
}

#[cfg(test)]
mod tests {
    use super::list_key;

    #[test]
    fn leading_dots_never_merge_relative_and_rooted_paths() {
        assert_eq!(list_key("././/README.md"), list_key(".//README.md"));
        assert_ne!(list_key(".//README.md"), list_key("/README.md"));
    }
}
