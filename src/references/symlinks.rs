//! Symlinks in an inventory, followed without filesystem access.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{ArtifactRef, canonical, first_below};

/// A symlink inside a project.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Symlink {
    /// The project whose root contains the symlink.
    pub project: String,
    /// The symlink's own project-relative path.
    pub path: String,
    /// What the symlink leads to.
    pub target: SymlinkTarget,
}

/// Where a symlink leads.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SymlinkTarget {
    /// A project-relative path to a file or directory in the inventory. The
    /// project root is the empty path. The caller checks that it exists: files
    /// below any other path are missing, not unavailable.
    Path(String),
    /// Not in the inventory, so references to the symlink or below it are
    /// unavailable.
    Unfollowed {
        /// Why, as the end of a sentence about the symlink.
        reason: String,
        /// Whether it could lead to files that the inventory lacks and that
        /// might define identifiers.
        may_hold_files: bool,
    },
}

/// Symlinks to follow in a row before giving up. Linux has the same limit.
const MAX_HOPS: usize = 40;

/// How many paths through symlinks to visit in one project.
#[derive(Clone, Copy)]
pub(super) struct Limit {
    paths: usize,
    /// Nested directories make paths long, so their total length has its own limit.
    bytes: usize,
}

impl Limit {
    pub(super) const PROJECT: Self = Self {
        paths: 1_000_000,
        bytes: 100_000_000,
    };

    /// Count one path. Returns whether it is within the limit.
    fn spend(&mut self, path: &str) -> bool {
        let (Some(paths), Some(bytes)) = (
            self.paths.checked_sub(1),
            self.bytes.checked_sub(path.len()),
        ) else {
            return false;
        };
        *self = Self { paths, bytes };
        true
    }
}

/// One directory that a path through symlinks has entered.
struct Level<'a> {
    /// Absent for the symlink that starts the path.
    directory: Option<&'a str>,
    /// Length of the current path up to this directory's entries.
    alias: usize,
    /// Length of the directory's own path, which the current path replaces.
    start: usize,
    /// Symlinks below the directory that are still to visit.
    symlinks: Box<dyn Iterator<Item = (&'a (String, String), &'a SymlinkTarget)> + 'a>,
}

/// Symlinks by project and path.
#[derive(Default)]
pub(super) struct Symlinks(BTreeMap<(String, String), SymlinkTarget>);

impl Symlinks {
    pub(super) fn insert(&mut self, symlink: Symlink) -> Result<(), String> {
        let Symlink {
            project,
            path,
            target,
        } = symlink;
        if !canonical(&path) {
            return Err(format!("noncanonical symlink path: {path}"));
        }
        if let SymlinkTarget::Path(target) = &target
            && !target.is_empty()
            && !canonical(target)
        {
            return Err(format!("noncanonical symlink target: {target}"));
        }
        if self.0.contains_key(&(project.clone(), path.clone())) {
            return Err(format!("duplicate symlink path: {path}"));
        }
        self.0.insert((project, path), target);
        Ok(())
    }

    /// The first symlink whose own path is below `directory`.
    pub(super) fn first_below(&self, project: &str, directory: &str) -> Option<&str> {
        first_below(&self.0, project, directory)
    }

    /// Replace every symlink in `path`, including its parent directories.
    ///
    /// # Errors
    /// Names the symlink that can't be followed.
    pub(super) fn follow(&self, project: &str, path: &str) -> Result<String, String> {
        let mut path = path.to_owned();
        if self.0.is_empty() {
            return Ok(path);
        }
        for _ in 0..MAX_HOPS {
            let Some((link, target)) = self.first(project, &path) else {
                return Ok(path);
            };
            match target {
                SymlinkTarget::Unfollowed { reason, .. } => {
                    return Err(failure(project, link, reason));
                }
                SymlinkTarget::Path(target) => {
                    path = match path[link.len()..].strip_prefix('/') {
                        Some(rest) => format!("{}{rest}", below(target)),
                        None => target.clone(),
                    };
                }
            }
        }
        Err(format!("{project}:{path} has too many levels of symlinks"))
    }

    /// The shortest leading part of `path` that is a symlink.
    fn first<'a>(&self, project: &str, path: &'a str) -> Option<(&'a str, &SymlinkTarget)> {
        path.match_indices('/')
            .map(|(end, _)| &path[..end])
            .chain([path])
            .find_map(|prefix| {
                let target = self.0.get(&(project.to_owned(), prefix.to_owned()))?;
                Some((prefix, target))
            })
    }

    /// Visit every other path to a file: a symlink to it, or a path below directory
    /// symlinks. A symlink that can't be followed gives its failure. A path does not
    /// enter a directory again from inside it, which would make the paths endless.
    /// Symlinks in separate directories that lead to each other still multiply, so
    /// each project has a limit. Returns why each project that passed it is
    /// incomplete.
    ///
    /// # Errors
    /// Stops at the first error that `visit` returns.
    pub(super) fn visit_aliases<'a>(
        &'a self,
        paths: &'a BTreeMap<(String, String), ArtifactRef>,
        limit: Limit,
        mut visit: impl FnMut(&str, &str, Result<&'a ArtifactRef, String>) -> Result<(), String>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut incomplete = BTreeMap::new();
        let mut remaining: BTreeMap<&str, Limit> = BTreeMap::new();
        for (key, target) in &self.0 {
            let project = key.0.as_str();
            let remaining = remaining.entry(project).or_insert(limit);
            let mut too_many = || {
                incomplete.insert(
                    project.to_owned(),
                    format!("project {project:?} has too many paths through symlinks"),
                );
            };
            // One buffer holds the current path, so memory doesn't grow with the
            // number of paths.
            let mut alias = String::new();
            let mut entered = BTreeSet::new();
            let mut levels = vec![Level {
                directory: None,
                alias: 0,
                start: 0,
                symlinks: Box::new(std::iter::once((key, target))),
            }];
            'walk: while let Some(level) = levels.last_mut() {
                let Some(((_, link), target)) = level.symlinks.next() else {
                    if let Some(directory) = level.directory {
                        entered.remove(directory);
                    }
                    levels.pop();
                    continue;
                };
                alias.truncate(level.alias);
                alias.push_str(&link[level.start..]);
                if !remaining.spend(&alias) {
                    too_many();
                    break;
                }
                let directory = match target {
                    SymlinkTarget::Unfollowed { reason, .. } => {
                        visit(project, &alias, Err(failure(project, link, reason)))?;
                        continue;
                    }
                    SymlinkTarget::Path(target) => target.as_str(),
                };
                if let Some(file) = paths.get(&(project.to_owned(), directory.to_owned())) {
                    visit(project, &alias, Ok(file))?;
                    continue;
                }
                if !entered.insert(directory) {
                    continue;
                }
                let prefix = below(directory);
                let start = prefix.len();
                let from = (project.to_owned(), prefix.clone());
                let inside = move |(other, path): &(String, String)| {
                    other == project && path.starts_with(&prefix)
                };
                alias.push('/');
                let length = alias.len();
                for ((_, path), file) in paths
                    .range(from.clone()..)
                    .take_while(|(key, _)| inside(key))
                {
                    alias.truncate(length);
                    alias.push_str(&path[start..]);
                    if !remaining.spend(&alias) {
                        too_many();
                        break 'walk;
                    }
                    visit(project, &alias, Ok(file))?;
                }
                levels.push(Level {
                    directory: Some(directory),
                    alias: length,
                    start,
                    symlinks: Box::new(
                        self.0.range(from..).take_while(move |(key, _)| inside(key)),
                    ),
                });
            }
        }
        Ok(incomplete)
    }

    /// Why the project might hold files that the inventory lacks.
    pub(super) fn unseen(&self, project: &str) -> Option<String> {
        self.0
            .iter()
            .filter(|((other, _), _)| other == project)
            .find_map(|((_, path), target)| match target {
                SymlinkTarget::Unfollowed {
                    reason,
                    may_hold_files: true,
                } => Some(failure(project, path, reason)),
                _ => None,
            })
    }
}

fn failure(project: &str, path: &str, reason: &str) -> String {
    format!("{project}:{path} is a symlink that {reason}")
}

/// The start of every path below `directory`, where the project root is empty.
pub(super) fn below(directory: &str) -> String {
    if directory.is_empty() {
        String::new()
    } else {
        format!("{directory}/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlinks_that_multiply_paths_make_the_project_incomplete() {
        let mut symlinks = Symlinks::default();
        for from in 0..6 {
            for to in (0..6).filter(|to| *to != from) {
                let symlink = Symlink {
                    project: "local".into(),
                    path: format!("d{from}/l{to}"),
                    target: SymlinkTarget::Path(format!("d{to}")),
                };
                assert_eq!(symlinks.insert(symlink), Ok(()));
            }
        }
        let count = |limit| {
            let mut visited = 0;
            let incomplete = symlinks.visit_aliases(&BTreeMap::new(), limit, |_, _, _| {
                visited += 1;
                Ok(())
            });
            (visited, incomplete.map(|projects| projects.len()))
        };
        assert_eq!(count(Limit::PROJECT), (0, Ok(0)));
        let few_paths = Limit {
            paths: 100,
            ..Limit::PROJECT
        };
        assert_eq!(count(few_paths), (0, Ok(1)));
        let short_paths = Limit {
            bytes: 1_000,
            ..Limit::PROJECT
        };
        assert_eq!(count(short_paths), (0, Ok(1)));
    }
}
