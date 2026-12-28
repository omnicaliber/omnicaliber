//! Finds the files in the sets of worker rules that compare files (ADR 0064).
//!
//! Rule tests can provide the whole tree in memory. On disk, the host records
//! directories it couldn't list so a rule never takes one for an empty directory.
use super::Host;
use crate::config::{CompiledSet, SetPattern, VERSION_CONTROL, compile_pattern};
use crate::rule_id::RuleId;
use globset::GlobMatcher;
use ignore::{
    Match,
    gitignore::{Gitignore, GitignoreBuilder},
};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

/// The most files that the sets of one rule can have.
const MAX_MEMBERS: usize = 10_000;

/// One file-set rule with the files in its sets.
pub struct FileSetRule {
    pub(crate) id: RuleId,
    pub(crate) sets: BTreeMap<String, FileSet>,
    /// Why the rule can't run, whatever the inputs are.
    pub(crate) problem: Option<String>,
    truncated: bool,
    /// The configuration's directory, with symlinks resolved.
    root: PathBuf,
    inline: bool,
    /// Inline members keep their names even if two paths lead to one file on disk.
    known: HashSet<PathBuf>,
}

/// The files in one set.
pub(crate) struct FileSet {
    pub(crate) files: Vec<SetPattern>,
    /// Every member in path order.
    pub(crate) members: Vec<Member>,
    /// What kept the host from finding every member.
    pub(crate) gaps: Vec<Gap>,
}

/// A file in a set.
#[derive(Clone)]
pub(crate) struct Member {
    /// The path relative to the configuration's directory, separated by `/`.
    pub(crate) path: String,
    pub(crate) absolute: PathBuf,
    /// Why the host can't read the file, when listing it already showed that.
    pub(crate) problem: Option<String>,
}

/// A path that could lead to more members.
pub(crate) struct Gap {
    /// The path from the configuration's directory.
    relative: PathBuf,
    pub(crate) absolute: PathBuf,
    /// Whether this is a directory that the host didn't list.
    directory: bool,
    pub(crate) reason: String,
}

/// What a run was asked to check, before the host expands or filters it.
pub enum Requested {
    /// A named file.
    File(PathBuf),
    /// A directory, which reaches every file below it.
    Directory(PathBuf),
    /// A glob relative to the current directory.
    Glob(Box<GlobMatcher>),
}

impl Requested {
    /// Read one command-line argument, as input discovery does: an existing path wins
    /// over a glob. Standard input is never a member.
    #[must_use]
    pub fn from_argument(argument: &Path) -> Option<Self> {
        if argument.as_os_str() == "-" {
            return None;
        }
        if argument.is_dir() {
            return Some(Self::Directory(argument.to_path_buf()));
        }
        let glob = argument
            .to_str()
            .filter(|text| text.contains(['*', '?', '[', '{']) && !argument.is_file());
        Some(match glob.map(compile_pattern) {
            Some(Ok(glob)) => Self::Glob(Box::new(glob.compile_matcher())),
            // Input discovery reports an invalid glob.
            Some(Err(_)) => return None,
            None => Self::File(argument.to_path_buf()),
        })
    }
}

impl FileSetRule {
    /// The rule's identity.
    #[must_use]
    pub const fn id(&self) -> &RuleId {
        &self.id
    }

    /// Why discovery may have missed members when checking override patterns.
    #[must_use]
    pub fn inventory_error(&self) -> Option<String> {
        self.sets
            .values()
            .flat_map(|set| &set.gaps)
            .next()
            .map(|gap| format!("{}: {}: {}", self.id, gap.absolute.display(), gap.reason))
            .or_else(|| {
                self.problem
                    .as_ref()
                    .filter(|_| self.truncated)
                    .map(|error| format!("{}: {error}", self.id))
            })
    }

    /// The absolute path of every member, which can repeat across sets.
    pub fn members(&self) -> impl Iterator<Item = &Path> {
        self.sets
            .values()
            .flat_map(|set| &set.members)
            .map(|member| member.absolute.as_path())
    }

    /// Whether a run on `requested` must run the rule. A rule that can't run is always
    /// due, because its sets can't say which inputs matter.
    #[must_use]
    pub fn due(&self, requested: &[Requested]) -> bool {
        self.problem.is_some() || self.reached_by(requested)
    }

    /// Whether `requested` includes a member, or a path that would be one if the host
    /// had listed its directory.
    #[must_use]
    pub fn reached_by(&self, requested: &[Requested]) -> bool {
        requested.iter().any(|requested| match requested {
            Requested::File(path) => {
                self.holds(path) || self.sets.values().any(|set| set.may_hold(path))
            }
            Requested::Directory(path) => {
                let directory = path.canonicalize().unwrap_or_else(|_| path.clone());
                self.known
                    .iter()
                    .any(|member| member.starts_with(&directory))
                    || self.sets.values().any(|set| set.may_hold_below(path))
            }
            Requested::Glob(glob) => {
                let start = literal_start(glob.glob().glob());
                let cwd = std::env::current_dir().and_then(|cwd| cwd.canonicalize());
                cwd.is_ok_and(|cwd| {
                    self.members().any(|member| {
                        own_path(member)
                            .strip_prefix(&cwd)
                            .is_ok_and(|path| glob.is_match(path))
                    })
                }) || self.sets.values().any(|set| set.may_hold_below(&start))
            }
        })
    }

    /// Whether this file is a member.
    #[must_use]
    pub fn holds(&self, path: &Path) -> bool {
        if self.inline {
            self.known.contains(path)
        } else {
            identities(path).any(|path| self.known.contains(&path))
        }
    }

    /// Whether a pattern matches `path`, so that a new file there can be a member.
    #[must_use]
    pub fn matches(&self, path: &Path) -> bool {
        let path = own_path(path);
        path.strip_prefix(&self.root).is_ok_and(|path| {
            self.sets
                .values()
                .flat_map(|set| &set.files)
                .any(|pattern| pattern.matches(path))
        })
    }
}

impl FileSet {
    /// The directories that the host didn't list.
    fn unlisted(&self) -> impl Iterator<Item = &Gap> {
        self.gaps.iter().filter(|gap| gap.directory)
    }

    /// Whether `path` matches the set's patterns below a directory that wasn't listed.
    fn may_hold(&self, path: &Path) -> bool {
        self.unlisted()
            .filter_map(|gap| gap.covers(path))
            .any(|path| self.files.iter().any(|pattern| pattern.matches(&path)))
    }

    /// Whether the set's patterns reach below the directory at `path`, when that is in a
    /// directory that wasn't listed.
    fn may_hold_below(&self, path: &Path) -> bool {
        self.unlisted()
            .filter_map(|gap| gap.covers(path))
            .any(|path| self.files.iter().any(|glob| glob.reaches_below(&path)))
    }
}

impl Gap {
    /// `path` relative to the configuration's directory, when it's this directory or one
    /// of the paths below it.
    fn covers(&self, path: &Path) -> Option<PathBuf> {
        let path = std::path::absolute(path).ok()?;
        let rest = path
            .strip_prefix(&self.absolute)
            .map(Path::to_path_buf)
            .or_else(|_| {
                own_path(&path)
                    .strip_prefix(own_path(&self.absolute))
                    .map(Path::to_path_buf)
            })
            .ok()?;
        Some(self.relative.join(rest))
    }
}

/// The directory that a glob names before its first component with glob characters.
/// Input discovery starts there, so it can enter a directory that a set doesn't list.
fn literal_start(glob: &str) -> PathBuf {
    let components: Vec<_> = glob.split('/').collect();
    let literal = components
        .iter()
        .take_while(|component| !component.contains(['*', '?', '[', '{']))
        .count();
    PathBuf::from(match components[..literal].join("/") {
        start if start.is_empty() && glob.starts_with('/') => "/".to_owned(),
        start if start.is_empty() => ".".to_owned(),
        start => start,
    })
}

/// A path with its directory resolved but its own name kept, so that a symlink to a
/// file stays distinct from that file.
#[must_use]
pub fn own_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    // A proposed path can have several missing directories. Resolve the existing
    // prefix before matching the rest against project-relative patterns.
    for directory in absolute.ancestors().skip(1) {
        match directory.canonicalize() {
            Ok(resolved) => {
                if let Ok(suffix) = absolute.strip_prefix(directory) {
                    return resolved.join(suffix);
                }
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => break,
        }
    }
    absolute
}

/// The paths that identify a file: its own, then the one that it leads to.
fn identities(path: &Path) -> impl Iterator<Item = PathBuf> {
    std::iter::once(own_path(path)).chain(path.canonicalize().ok())
}

impl Host {
    /// List the files of every enabled rule that compares files. `selected` restricts
    /// the rules, unless it's empty. This starts no program.
    ///
    /// # Errors
    /// Rejects an invalid rule identity.
    pub fn file_sets(&self, selected: &[String]) -> Result<Vec<FileSetRule>, String> {
        self.file_sets_with_proposed(selected, &[])
    }

    pub(crate) fn preview_inventory(
        &self,
        inventory: &crate::config::plugins::FileSet,
    ) -> Result<(FileSet, Option<String>), String> {
        let set = CompiledSet::new(inventory, &self.root)?;
        let texts = self.texts();
        let inline = texts.is_inline().then(|| texts.paths());
        let listed = list(&self.root, &set, MAX_MEMBERS, inline.as_deref(), &[])
            .map_err(|_| format!("role has more than {MAX_MEMBERS} files"))?;
        Ok((listed.set, listed.unmatched))
    }

    pub(crate) fn file_sets_with_proposed(
        &self,
        selected: &[String],
        proposed: &[PathBuf],
    ) -> Result<Vec<FileSetRule>, String> {
        let texts = self.texts();
        let inline = texts.is_inline().then(|| texts.paths());
        self.config
            .file_set_rules(selected)
            .map(|(id, sets)| {
                let mut rule = FileSetRule {
                    id: RuleId::new(id)?,
                    sets: BTreeMap::new(),
                    problem: None,
                    truncated: false,
                    root: self
                        .root
                        .canonicalize()
                        .unwrap_or_else(|_| self.root.clone()),
                    inline: inline.is_some(),
                    known: HashSet::new(),
                };
                let mut remaining = MAX_MEMBERS;
                for (name, set) in sets {
                    let Ok(listed) = list(&self.root, set, remaining, inline.as_deref(), proposed) else {
                        rule.truncated = true;
                        rule.problem = Some(format!(
                            "the rule's sets have more than {MAX_MEMBERS} files; narrow `files` or add `exclude`"
                        ));
                        break;
                    };
                    remaining -= listed.set.members.len();
                    if rule.problem.is_none()
                        && let Some(pattern) = listed.unmatched
                    {
                        let gap = listed.set.gaps.first().map_or_else(String::new, |gap| {
                            format!(" ({}: {})", gap.absolute.display(), gap.reason)
                        });
                        rule.problem =
                            Some(format!("set {name}: {pattern:?} matches no file{gap}"));
                    }
                    rule.sets.insert(name.clone(), listed.set);
                }
                rule.known = if rule.inline {
                    rule.members().map(Path::to_owned).collect()
                } else {
                    rule.members().flat_map(identities).collect()
                };
                Ok(rule)
            })
            .collect()
    }
}

/// A set has more files than a rule can have.
struct Full;

struct Listed {
    set: FileSet,
    /// The first required pattern that matches no member.
    unmatched: Option<String>,
}

/// Find the members of one set below `root`.
fn list(
    root: &Path,
    set: &CompiledSet,
    limit: usize,
    inline: Option<&[PathBuf]>,
    proposed: &[PathBuf],
) -> Result<Listed, Full> {
    let resolved = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut walk = Walk {
        root,
        resolved: &resolved,
        inline: inline.is_some(),
        set,
        globs: set
            .patterns
            .iter()
            .filter(|pattern| !pattern.literal())
            .collect(),
        ignores: Vec::new(),
        found: BTreeMap::new(),
        gaps: Vec::new(),
        limit,
    };
    if let Some(paths) = inline {
        for path in paths {
            if let Ok(relative) = path.strip_prefix(root)
                && set.patterns.iter().any(|pattern| pattern.matches(relative))
            {
                walk.file(relative)?;
            }
        }
    } else {
        for pattern in set.patterns.iter().filter(|pattern| pattern.literal()) {
            walk.literal(Path::new(&pattern.text))?;
        }
        if !walk.globs.is_empty() {
            for directory in above_in_work_tree(&resolved) {
                walk.read_ignore_file(&directory, &directory.join(".gitignore"));
            }
            walk.directory(Path::new(""))?;
        }
        // Proposed members have no on-disk metadata. An executable fixture plan
        // requires their contents in memory before discovery.
        walk.inline = true;
        for path in proposed {
            if let Ok(relative) = path.strip_prefix(&resolved) {
                let outer = walk.ignores.len();
                walk.proposed(relative)?;
                walk.ignores.truncate(outer);
            }
        }
    }
    let Walk { found, gaps, .. } = walk;
    let unmatched = set
        .patterns
        .iter()
        .find(|pattern| pattern.required && !found.keys().any(|path| pattern.matches(path)))
        .map(|pattern| pattern.text.clone());
    // A symlink to another member would put one file in the set twice.
    let files: HashSet<_> = found
        .values()
        .filter(|found| inline.is_none() && !found.symlink)
        .filter_map(|found| found.member.absolute.canonicalize().ok())
        .collect();
    let mut members: Vec<_> = found
        .into_values()
        .filter(|found| {
            !found.symlink
                || found
                    .member
                    .absolute
                    .canonicalize()
                    .map_or(true, |target| !files.contains(&target))
        })
        .map(|found| found.member)
        .collect();
    members.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(Listed {
        set: FileSet {
            files: set.patterns.clone(),
            members,
            gaps,
        },
        unmatched,
    })
}

/// The directories above `root` in its Git work tree, outermost first. Outside a work
/// tree there are none, so only the ignore files below `root` count.
fn above_in_work_tree(root: &Path) -> Vec<PathBuf> {
    let mut above = Vec::new();
    for directory in root.ancestors() {
        if directory != root {
            above.push(directory.to_path_buf());
        }
        // A linked work tree has a `.git` file.
        if directory.join(".git").symlink_metadata().is_ok() {
            above.reverse();
            return above;
        }
    }
    Vec::new()
}

struct Found {
    member: Member,
    symlink: bool,
}

struct Walk<'a> {
    /// The configuration's directory as it was named, which every reported path starts with.
    root: &'a Path,
    resolved: &'a Path,
    inline: bool,
    set: &'a CompiledSet,
    globs: Vec<&'a SetPattern>,
    /// The ignore files that apply to the current directory, outermost first.
    ignores: Vec<Gitignore>,
    found: BTreeMap<PathBuf, Found>,
    gaps: Vec<Gap>,
    limit: usize,
}

impl Walk<'_> {
    fn gap(&mut self, relative: &Path, directory: bool, reason: String) {
        if !self.gaps.iter().any(|gap| gap.relative == relative) {
            self.gaps.push(Gap {
                relative: relative.to_path_buf(),
                absolute: self.root.join(relative),
                directory,
                reason,
            });
        }
    }

    fn reaches_below(&self, relative: &Path) -> bool {
        self.globs
            .iter()
            .any(|pattern| pattern.reaches_below(relative))
    }

    fn ignored(&self, relative: &Path, directory: bool) -> bool {
        let path = self.resolved.join(relative);
        // The innermost ignore file that names the path decides.
        self.ignores
            .iter()
            .rev()
            .find_map(|ignore| match ignore.matched(&path, directory) {
                Match::Ignore(_) => Some(true),
                Match::Whitelist(_) => Some(false),
                Match::None => None,
            })
            .unwrap_or(false)
    }

    /// Read one ignore file for the paths below `directory`.
    fn read_ignore_file(&mut self, directory: &Path, file: &Path) {
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                let relative = file
                    .strip_prefix(self.resolved)
                    .unwrap_or(file)
                    .to_path_buf();
                self.gap(&relative, false, format!("can't read the file: {error}"));
                return;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut builder = GitignoreBuilder::new(directory);
        for line in text.strip_prefix('\u{feff}').unwrap_or(&text).lines() {
            // As in Git, a line that isn't a valid pattern matches nothing.
            let _ = builder.add_line(None, line);
        }
        if let Ok(ignore) = builder.build() {
            self.ignores.push(ignore);
        }
    }

    /// A new file has no directory entry. Follow the same ignore rules down
    /// its parent chain, including when the last directories are also new.
    fn proposed(&mut self, relative: &Path) -> Result<(), Full> {
        for part in relative.components() {
            let std::path::Component::Normal(name) = part else {
                return Ok(());
            };
            if VERSION_CONTROL.iter().any(|known| name == *known) {
                return Ok(());
            }
        }
        if self
            .set
            .patterns
            .iter()
            .any(|pattern| pattern.literal() && pattern.matches(relative))
        {
            return self.file(relative);
        }
        if !self.globs.iter().any(|pattern| pattern.matches(relative)) {
            return Ok(());
        }
        let mut directory = PathBuf::new();
        self.read_ignore_file(self.resolved, &self.resolved.join(".gitignore"));
        for name in relative.parent().into_iter().flatten() {
            directory.push(name);
            let path = self.resolved.join(&directory);
            if self.ignored(&directory, true)
                || self.excludes_directory(&directory)
                || path.is_symlink()
            {
                return Ok(());
            }
            self.read_ignore_file(&path, &path.join(".gitignore"));
        }
        if !self.ignored(relative, false) {
            self.file(relative)?;
        }
        Ok(())
    }

    /// Add the members below one directory that nothing excludes.
    fn directory(&mut self, relative: &Path) -> Result<(), Full> {
        let path = self.resolved.join(relative);
        let entries = std::fs::read_dir(&path).and_then(Iterator::collect::<Result<Vec<_>, _>>);
        let mut entries = match entries {
            Ok(entries) => entries,
            Err(error) => {
                self.gap(relative, true, format!("can't list the directory: {error}"));
                return Ok(());
            }
        };
        entries.sort_by_key(std::fs::DirEntry::file_name);
        let outer = self.ignores.len();
        self.read_ignore_file(&path, &path.join(".gitignore"));
        for entry in entries {
            let name = entry.file_name();
            if VERSION_CONTROL.iter().any(|known| name == *known) {
                continue;
            }
            let relative = relative.join(&name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if self.reaches_below(&relative)
                        && !self.excludes_directory(&relative)
                        && !self.ignored(&relative, true)
                    {
                        self.directory(&relative)?;
                    }
                }
                Ok(kind) if kind.is_symlink() && entry.path().is_dir() => {
                    self.linked_directory(&relative);
                }
                Ok(_) | Err(_) => {
                    if self.globs.iter().any(|pattern| pattern.matches(&relative))
                        && !self.ignored(&relative, false)
                    {
                        self.file(&relative)?;
                    }
                }
            }
        }
        self.ignores.truncate(outer);
        Ok(())
    }

    fn excludes_directory(&self, relative: &Path) -> bool {
        self.set
            .exclude
            .excludes_directory(&self.root.join(relative))
    }

    /// Record a symlink to a directory that could hold members.
    fn linked_directory(&mut self, relative: &Path) {
        // To Git a symlink is a file, so `name` ignores it and `name/` doesn't. Either
        // one says that the project doesn't want what is below.
        if self.reaches_below(relative)
            && !self.excludes_directory(relative)
            && !self.ignored(relative, true)
            && !self.ignored(relative, false)
        {
            self.gap(
                relative,
                true,
                "a symbolic link to a directory isn't followed".into(),
            );
        }
    }

    /// Add the file that a pattern without glob characters names.
    fn literal(&mut self, relative: &Path) -> Result<(), Full> {
        if relative
            .iter()
            .any(|name| VERSION_CONTROL.iter().any(|known| name == *known))
        {
            return Ok(());
        }
        let mut directory = PathBuf::new();
        for name in relative.parent().into_iter().flatten() {
            directory.push(name);
            let path = self.root.join(&directory);
            if path.is_symlink() && path.is_dir() {
                if !self.excludes_directory(&directory) {
                    self.gap(
                        &directory,
                        true,
                        "a symbolic link to a directory isn't followed".into(),
                    );
                }
                return Ok(());
            }
        }
        let path = self.root.join(relative);
        match path.symlink_metadata() {
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(())
            }
            // Only a file can be a member.
            Ok(_) if path.is_dir() => Ok(()),
            Ok(_) | Err(_) => self.file(relative),
        }
    }

    /// Add one matched path that isn't a directory.
    fn file(&mut self, relative: &Path) -> Result<(), Full> {
        let absolute = self.root.join(relative);
        if self.found.contains_key(relative) || self.set.exclude.excludes_file(&absolute) {
            return Ok(());
        }
        if self.found.len() == self.limit {
            return Err(Full);
        }
        let (symlink, problem) = if self.inline {
            (false, None)
        } else {
            let symlink = absolute.is_symlink();
            (symlink, self.unreadable(relative, &absolute, symlink))
        };
        self.found.insert(
            relative.to_path_buf(),
            Found {
                member: Member {
                    path: relative
                        .iter()
                        .map(std::ffi::OsStr::to_string_lossy)
                        .collect::<Vec<_>>()
                        .join("/"),
                    absolute,
                    problem,
                },
                symlink,
            },
        );
        Ok(())
    }

    /// Why a member can't be read, as far as its name and metadata show.
    fn unreadable(&self, relative: &Path, absolute: &Path, symlink: bool) -> Option<String> {
        if relative.to_str().is_none() {
            return Some("workers need a UTF-8 path".into());
        }
        if symlink {
            match absolute.canonicalize() {
                Err(error) => return Some(format!("broken symbolic link: {error}")),
                Ok(target) if !target.starts_with(self.resolved) => {
                    return Some(
                        "the symbolic link leads outside the configuration's directory".into(),
                    );
                }
                Ok(_) => {}
            }
        }
        match absolute.metadata() {
            Err(error) => Some(error.to_string()),
            Ok(metadata) if !metadata.is_file() => Some("not a regular file".into()),
            Ok(_) => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    struct Tree(tempfile::TempDir);

    impl Tree {
        fn new(files: &[(&str, &str)]) -> Self {
            let tree = Self(tempfile::tempdir().unwrap());
            for (path, text) in files {
                tree.write(path, text);
            }
            tree
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn list(&self, below: &str, set: serde_json::Value, limit: usize) -> Result<Listed, Full> {
            let root = self.0.path().join(below);
            let set = serde_json::from_value(set).unwrap();
            list(
                &root,
                &CompiledSet::new(&set, &root).unwrap(),
                limit,
                None,
                &[],
            )
        }

        fn members(&self, set: serde_json::Value) -> Vec<String> {
            let Ok(listed) = self.list("", set, MAX_MEMBERS) else {
                panic!("too many members");
            };
            assert!(listed.set.gaps.is_empty());
            paths(&listed)
        }
    }

    fn paths(listed: &Listed) -> Vec<String> {
        let members = &listed.set.members;
        members.iter().map(|member| member.path.clone()).collect()
    }

    #[test]
    fn members_follow_gitignore_and_the_set_alone() {
        let tree = Tree::new(&[
            (".gitignore", "build/\n*.log.yml\n"),
            (".ignore", "a.yml\n"),
            (".git/config.yml", ""),
            (".git/info/exclude", "a.yml\n"),
            (".github/ci.yml", ""),
            ("a.yml", ""),
            ("a.log.yml", ""),
            ("build/out.yml", ""),
            ("nested/.gitignore", "x.yml\n!keep.log.yml\n"),
            ("nested/x.yml", ""),
            ("nested/y.yml", ""),
            ("nested/keep.log.yml", ""),
            ("vendor/z.yml", ""),
        ]);
        let set = serde_json::json!({"files": ["**/*.yml"], "exclude": ["vendor"]});
        assert_eq!(
            tree.members(set),
            [
                ".github/ci.yml",
                "a.yml",
                "nested/keep.log.yml",
                "nested/y.yml"
            ]
        );
        // A path that names one file is a member even when it's ignored.
        let set = serde_json::json!({"files": ["build/out.yml", "nested/*.yml"]});
        assert_eq!(
            tree.members(set),
            ["build/out.yml", "nested/keep.log.yml", "nested/y.yml"]
        );
        let set = serde_json::json!({"files": [".git/config.yml", "a.yml"]});
        assert_eq!(tree.members(set), ["a.yml"]);
    }

    #[test]
    fn ignore_files_above_the_configuration_count_only_in_a_work_tree() {
        let tree = Tree::new(&[
            (".gitignore", "a.yml\n"),
            ("app/a.yml", ""),
            ("app/b.yml", ""),
        ]);
        let members = || {
            let set = serde_json::json!({"files": ["*.yml"]});
            paths(&tree.list("app", set, MAX_MEMBERS).ok().unwrap())
        };
        assert_eq!(members(), ["a.yml", "b.yml"]);
        tree.write(".git/HEAD", "");
        assert_eq!(members(), ["b.yml"]);
    }

    #[test]
    fn a_limit_and_an_unmatched_pattern_are_reported() {
        let tree = Tree::new(&[("a.yml", ""), ("b.yml", ""), ("c.json", "")]);
        let set = serde_json::json!({"files": ["*.yml", "*.toml", "d.json"]});
        assert!(tree.list("", set.clone(), 1).is_err());
        let listed = tree.list("", set, 2).ok().unwrap();
        assert_eq!(listed.unmatched.as_deref(), Some("*.toml"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_is_a_member_unless_its_target_is_one() {
        use std::os::unix::fs::symlink;
        let tree = Tree::new(&[("set/a.yml", ""), ("other/b.yml", "")]);
        let outside = Tree::new(&[("c.yml", "")]);
        let root = tree.0.path();
        symlink("a.yml", root.join("set/link-a.yml")).unwrap();
        symlink("../other/b.yml", root.join("set/link-b.yml")).unwrap();
        symlink("missing.yml", root.join("set/link-broken.yml")).unwrap();
        symlink(
            outside.0.path().join("c.yml"),
            root.join("set/link-outside.yml"),
        )
        .unwrap();
        let set = serde_json::json!({"files": ["set/*.yml"]});
        let listed = tree.list("", set, MAX_MEMBERS).ok().unwrap();
        let members: Vec<_> = listed
            .set
            .members
            .iter()
            .map(|member| (member.path.as_str(), member.problem.is_some()))
            .collect();
        assert_eq!(
            members,
            [
                ("set/a.yml", false),
                ("set/link-b.yml", false),
                ("set/link-broken.yml", true),
                ("set/link-outside.yml", true),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_unlisted_directory_is_a_gap_only_where_a_member_could_be() {
        let tree = Tree::new(&[("set/a.yml", ""), ("shared/b.yml", "")]);
        std::os::unix::fs::symlink("../shared", tree.0.path().join("set/linked")).unwrap();
        let gaps = |pattern: &str| {
            let set = serde_json::json!({"files": [pattern]});
            let listed = tree.list("", set, MAX_MEMBERS).ok().unwrap();
            listed.set.gaps.len()
        };
        assert_eq!(gaps("set/*.yml"), 0);
        assert_eq!(gaps("set/**/*.yml"), 1);
        assert_eq!(gaps("set/linked/b.yml"), 1);
    }
}
