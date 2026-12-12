//! Find and read the configuration file that a command uses.
use std::{
    io,
    path::{Path, PathBuf},
};

use omnicaliber_core::config::Config;

/// File names that the search accepts.
const NAMES: [&str; 2] = ["omnicaliber.json", "omnicaliber.json5"];

/// The result of looking for a configuration file.
pub(crate) struct Found {
    /// The file to use. `None` means that the default rules apply.
    pub(crate) path: Option<PathBuf>,
    /// Set when the default rules apply, so that a run under the wrong policy
    /// doesn't pass silently. Says where the search looked.
    pub(crate) notice: Option<String>,
}

/// A configuration and the file it came from.
pub(crate) struct Loaded {
    pub(crate) config: Config,
    /// The directory that the configuration's paths resolve against.
    pub(crate) root: PathBuf,
    /// See [`Found::path`].
    pub(crate) path: Option<PathBuf>,
    /// See [`Found::notice`].
    pub(crate) notice: Option<String>,
}

/// The user who owns a file or directory, without following a final symlink.
#[cfg(unix)]
fn owner(path: &Path) -> io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    path.symlink_metadata().map(|metadata| metadata.uid())
}

/// Other platforms have no numeric owner to compare.
#[cfg(not(unix))]
fn owner(_path: &Path) -> io::Result<u32> {
    Ok(0)
}

/// The directories to search, nearest first.
struct Scope<'a> {
    directories: Vec<&'a Path>,
    /// The `.git` entry that ends the search, when parents are included.
    marker: Option<PathBuf>,
    /// Why parents were left out, if the search couldn't tell where to end.
    unreadable: Option<String>,
}

/// `start` and its parents up to the root of the Git work tree that contains it.
/// Outside Git the search stays in `start`.
fn scope(start: &Path) -> Scope<'_> {
    let only_start = |unreadable| Scope {
        directories: vec![start],
        marker: None,
        unreadable,
    };
    for (depth, directory) in start.ancestors().enumerate() {
        // A linked worktree or submodule has a `.git` file instead of a directory.
        let marker = directory.join(".git");
        match marker.symlink_metadata() {
            Ok(_) => {
                return Scope {
                    directories: start.ancestors().take(depth + 1).collect(),
                    marker: Some(marker),
                    unreadable: None,
                };
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return only_start(Some(format!("{}: {error}", marker.display()))),
        }
    }
    only_start(None)
}

/// Every place where a file could appear and change the result of [`find`].
pub(crate) fn candidates(explicit: Option<&Path>, start: &Path) -> Vec<PathBuf> {
    explicit.map_or_else(
        || {
            scope(start)
                .directories
                .iter()
                .flat_map(|directory| NAMES.map(|name| directory.join(name)))
                .collect()
        },
        |path| vec![start.join(path)],
    )
}

/// Resolve a configuration file from an explicit path, or search for the nearest
/// one from `start`.
pub(crate) fn find(explicit: Option<&Path>, start: &Path) -> Result<Found, String> {
    find_owned(explicit, start, &owner)
}

/// A configuration can name programs to run, so one that another user planted
/// must not apply. Anyone can create `.git` in a shared directory such as `/tmp`,
/// so a parent's configuration counts only when `start`'s owner also owns the
/// file, every parent in the work tree, and the `.git`. One that doesn't count
/// fails the run, because the default rules could pass what the project rejects.
fn find_owned(
    explicit: Option<&Path>,
    start: &Path,
    owner: &impl Fn(&Path) -> io::Result<u32>,
) -> Result<Found, String> {
    if let Some(path) = explicit {
        return Ok(Found {
            path: Some(start.join(path)),
            notice: None,
        });
    }
    let Scope {
        directories,
        marker,
        unreadable,
    } = scope(start);
    for directory in &directories {
        let Some(path) = in_directory(directory)? else {
            continue;
        };
        if *directory != start {
            let owner =
                |path: &Path| owner(path).map_err(|error| format!("{}: {error}", path.display()));
            let mine = owner(start)?;
            let parents = directories.iter().skip(1).copied();
            for related in parents.chain(marker.as_deref()).chain([path.as_path()]) {
                if owner(related)? != mine {
                    return Err(format!(
                        "{} was not used, because {} and {} have different owners; to use it, \
                         name it with --config, or start a server with its directory as --root",
                        path.display(),
                        related.display(),
                        start.display()
                    ));
                }
            }
        }
        return Ok(Found {
            path: Some(path),
            notice: None,
        });
    }
    let parents = directories
        .last()
        .filter(|last| **last != start)
        .map_or_else(String::new, |last| {
            format!(" or its parents up to {}", last.display())
        });
    let reason = unreadable.map_or_else(String::new, |reason| {
        format!(" (parents were not searched: {reason})")
    });
    Ok(Found {
        path: None,
        notice: Some(format!(
            "no omnicaliber.json or omnicaliber.json5 in {}{parents}{reason}; using the default rules",
            start.display()
        )),
    })
}

/// The configuration file in one directory.
fn in_directory(directory: &Path) -> Result<Option<PathBuf>, String> {
    let mut found = Vec::new();
    for name in NAMES {
        let path = directory.join(name);
        match path.symlink_metadata() {
            Ok(_) => found.push(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    if found.len() > 1 {
        return Err(format!(
            "both omnicaliber.json and omnicaliber.json5 exist in {}; choose one with --config",
            directory.display()
        ));
    }
    Ok(found.pop())
}

/// Load and parse configuration from an explicit path or the search.
pub(crate) fn read_config_from(explicit: Option<&Path>, start: &Path) -> Result<Loaded, String> {
    let Found { path, notice, .. } = find(explicit, start)?;
    let Some(path) = path else {
        return Ok(Loaded {
            config: Config::default(),
            root: start.to_path_buf(),
            path,
            notice,
        });
    };
    let config = Config::read(&path)?;
    let root = path
        .parent()
        .ok_or("configuration must have a parent directory")?
        .to_path_buf();
    Ok(Loaded {
        config,
        root,
        path: Some(path),
        notice,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures and assertions")]
    use super::*;

    /// `repo/a/b` below a directory that also has a configuration.
    fn tree() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let repo = directory.path().join("repo");
        std::fs::create_dir_all(repo.join("a/b")).unwrap();
        std::fs::write(directory.path().join("omnicaliber.json"), "{}").unwrap();
        (directory, repo)
    }

    #[test]
    fn the_nearest_configuration_wins_and_the_search_stops_at_the_work_tree_root() {
        let (_directory, repo) = tree();
        let start = repo.join("a/b");
        std::fs::create_dir(repo.join(".git")).unwrap();
        assert_eq!(find(None, &start).unwrap().path, None);
        let notice = find(None, &start).unwrap().notice.unwrap();
        assert!(
            notice.contains(&format!("up to {};", repo.display())),
            "{notice}"
        );

        let outer = repo.join("omnicaliber.json5");
        std::fs::write(&outer, "{}").unwrap();
        assert_eq!(find(None, &start).unwrap().path, Some(outer));
        assert_eq!(find(None, &start).unwrap().notice, None);

        let nearer = repo.join("a/omnicaliber.json");
        std::fs::write(&nearer, "{}").unwrap();
        assert_eq!(find(None, &start).unwrap().path, Some(nearer));
    }

    #[test]
    fn a_linked_worktree_or_submodule_bounds_the_search() {
        let (_directory, repo) = tree();
        std::fs::create_dir(repo.join(".git")).unwrap();
        std::fs::write(repo.join("omnicaliber.json"), "{}").unwrap();
        std::fs::write(repo.join("a/.git"), "gitdir: elsewhere").unwrap();
        assert_eq!(find(None, &repo.join("a/b")).unwrap().path, None);
    }

    #[test]
    fn outside_git_only_the_starting_directory_is_read() {
        let (directory, repo) = tree();
        assert_eq!(find(None, &repo).unwrap().path, None);
        assert!(find(None, directory.path()).unwrap().path.is_some());
    }

    #[test]
    fn two_names_in_one_parent_are_ambiguous() {
        let (_directory, repo) = tree();
        std::fs::create_dir(repo.join(".git")).unwrap();
        for name in NAMES {
            std::fs::write(repo.join(name), "{}").unwrap();
        }
        let error = find(None, &repo.join("a")).err().unwrap();
        assert!(error.contains(&repo.display().to_string()), "{error}");
    }

    #[test]
    fn a_parent_configuration_that_another_user_could_have_planted_is_an_error() {
        let (_directory, repo) = tree();
        let start = repo.join("a/b");
        let config = repo.join("omnicaliber.json");
        std::fs::create_dir(repo.join(".git")).unwrap();
        let search = |foreign: &Path| {
            let owner = |path: &Path| Ok(u32::from(path == foreign));
            find_owned(None, &start, &owner)
        };
        // With no file to refuse, the default rules apply as usual.
        assert!(search(&repo.join(".git")).unwrap().notice.is_some());

        std::fs::write(&config, "{}").unwrap();
        assert_eq!(search(Path::new("")).unwrap().path.as_ref(), Some(&config));
        for foreign in [&repo, &repo.join("a"), &repo.join(".git"), &config] {
            let error = search(foreign).err().unwrap();
            assert!(error.contains(&config.display().to_string()), "{error}");
            assert!(error.contains(&foreign.display().to_string()), "{error}");
        }

        // The directory that the user chose needs no such check.
        let chosen = start.join("omnicaliber.json");
        std::fs::write(&chosen, "{}").unwrap();
        assert_eq!(search(&repo.join(".git")).unwrap().path, Some(chosen));
    }
}
