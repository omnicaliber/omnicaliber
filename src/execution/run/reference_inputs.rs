//! Load local project inventories for reference checks and project relationships.
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

use crate::{
    artifacts::markdown::Document,
    classify::{ArtifactSignals, deterministic},
    config::{NamespacePlan, ScopedConfig},
    execution::views::ProjectInputs,
    references::{
        ArtifactRef, HeadingAnchors, Inventory, ReferenceIndex, ReferenceType, Scope, SiteRoute,
        Symlink, SymlinkTarget, TargetSource,
    },
    relationships::supersession::{
        ReplacementId, SupersessionDeclaration, SupersessionOverlay, SupersessionRecord,
    },
};
use serde::Deserialize;

use super::read_log::ReadLog;
use crate::{plugins::resolved_path, texts::Texts};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    projects: Vec<Project>,
    #[serde(default)]
    reference_types: Vec<ReferenceType>,
    #[serde(default)]
    supersession: Option<SupersessionDeclaration>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    name: String,
    root: PathBuf,
    revision: String,
    /// Leave out paths that `.gitignore` files under the root ignore.
    #[serde(default)]
    gitignore: bool,
    /// How headings become anchors, so links to headings can be checked.
    #[serde(default)]
    heading_anchors: Option<HeadingAnchors>,
    /// Whether fragments such as `#L10` name lines.
    #[serde(default)]
    line_links: bool,
    #[serde(default)]
    site_routes: Vec<SiteRoute>,
}

/// Reads link targets from the project roots, and logs the paths looked up there.
struct Roots {
    paths: BTreeMap<String, PathBuf>,
    log: ReadLog,
    texts: Texts,
}

impl TargetSource for Roots {
    fn looked_up(&self, project: &str, path: &str) {
        if let Some(root) = self.paths.get(project) {
            self.log.note_below(root, path);
        }
    }

    fn read(&self, target: &ArtifactRef) -> Result<String, String> {
        let root = self
            .paths
            .get(&target.project)
            .ok_or("the project has no root")?;
        read_text(&root.join(&target.path), &self.texts)
    }
}

/// The project inventory that references and project relationships resolve against.
pub struct ReferenceInputs {
    index: ReferenceIndex,
    inline: bool,
    configuration: String,
    targets: BTreeMap<PathBuf, ArtifactRef>,
    supersession: Option<Box<SupersessionOverlay>>,
    /// Why the inventory can't support any conclusion, when an entry is missing
    /// from it.
    unavailable: Option<String>,
}

fn configuration_digest(source: &str, roots: &BTreeMap<String, PathBuf>) -> String {
    let root_paths: Vec<_> = roots
        .values()
        .map(|root| root.as_os_str().as_encoded_bytes())
        .collect();
    crate::execution::identity::digest(
        "project-inputs-v1",
        &serde_json::json!([source, root_paths]),
    )
}

#[cfg(test)]
thread_local! {
    pub(in crate::execution) static INVENTORY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ReferenceInputs {
    /// Inventory the declared projects. A supersession declaration also reads
    /// the front matter of every Markdown file the configuration's deterministic
    /// facet signals assign the declared type.
    ///
    /// An entry that can't be inventoried is not an error here: [`Self::project`]
    /// reports it to the rules that read project inputs, so other rules still run.
    ///
    /// `texts` stand for the files at their paths, except the inputs file itself. One
    /// below a root joins the inventory even if it has no file. Inline cases
    /// supply the entire inventory under each configured root.
    ///
    /// `log` receives the inputs file, a root that is a symlink or can't be used,
    /// each supersession record, and later each path that a reference looks up. It
    /// doesn't receive the rest of the inventory, so a new file that defines an
    /// identifier or an edited `.gitignore` can change results without changing a
    /// logged path.
    ///
    /// # Errors
    /// Rejects an invalid project inputs file, such as one with unknown fields, a
    /// root that is not a directory, or overlapping roots.
    pub fn read(
        path: &Path,
        config: &ScopedConfig,
        log: &ReadLog,
        texts: &Texts,
    ) -> Result<Self, String> {
        #[cfg(test)]
        INVENTORY_READS.set(INVENTORY_READS.get() + 1);
        log.note(path);
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let inputs: Inputs =
            serde_json::from_str(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        let mut targets = BTreeMap::new();
        let mut scopes = Vec::new();
        let mut roots: BTreeMap<String, PathBuf> = BTreeMap::new();
        let mut gaps = Gaps::default();
        let mut symlinks = Vec::new();
        for project in inputs.projects {
            let declared = base.join(&project.root);
            if declared.is_symlink() {
                log.note(&declared);
            }
            let root = std::fs::canonicalize(&declared).map_err(|e| {
                log.note(&declared);
                format!("{}: {e}", project.root.display())
            })?;
            if !root.is_dir() {
                log.note(&declared);
                return Err(format!(
                    "{}: reference root must be a directory",
                    root.display()
                ));
            }
            if roots
                .values()
                .any(|other| root.starts_with(other) || other.starts_with(&root))
            {
                return Err(format!("overlapping reference root: {}", root.display()));
            }
            roots.insert(project.name.clone(), root.clone());
            let known = gaps.0.len();
            let mut walk = Walk {
                project: &project,
                root: &root,
                targets: &mut targets,
                gaps: &mut gaps,
                directories: BTreeSet::from([root.clone()]),
                symlinks: BTreeMap::new(),
            };
            walk.populate(texts)?;
            symlinks.extend(walk.symlinks());
            scopes.push(Scope {
                name: project.name,
                complete: gaps.0.len() == known,
                heading_anchors: project.heading_anchors,
                line_links: project.line_links,
                site_routes: project.site_routes,
            });
        }
        let index = ReferenceIndex::new(Inventory {
            projects: scopes,
            targets: targets.values().cloned().collect(),
            symlinks,
            reference_types: inputs.reference_types,
        })?
        .with_source(Box::new(Roots {
            paths: roots.clone(),
            log: log.clone(),
            texts: texts.clone(),
        }));
        let supersession = inputs
            .supersession
            .map(|declaration| {
                let records = records(
                    &declaration,
                    config,
                    (&targets, texts),
                    &roots,
                    &index,
                    &mut gaps,
                )?;
                for record in &records {
                    if let Some(root) = roots.get(&record.target.project) {
                        log.note_below(root, &record.target.path);
                    }
                }
                Ok::<_, String>(SupersessionOverlay::build(records, &declaration, &index))
            })
            .transpose()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self {
            inline: texts.is_inline(),
            configuration: configuration_digest(&source, &roots),
            index,
            targets,
            supersession: supersession.map(Box::new),
            unavailable: gaps.message(),
        })
    }

    /// The inventory and this input's place in it; core extracts the
    /// references from the input's Markdown view.
    ///
    /// # Errors
    /// Names an entry that the inventory lacks. Without it, the inventory can't
    /// show that a target is missing or unique.
    pub fn project(&self, path: Option<&Path>) -> Result<ProjectInputs<'_>, &str> {
        if let Some(reason) = &self.unavailable {
            return Err(reason);
        }
        Ok(self.inputs(path))
    }

    /// Keep usable matches when the inventory has gaps. The caller must fail the set.
    pub(crate) fn for_collection(&self, path: &Path) -> (ProjectInputs<'_>, Option<&str>) {
        (self.inputs(Some(path)), self.unavailable.as_deref())
    }

    fn inputs(&self, path: Option<&Path>) -> ProjectInputs<'_> {
        ProjectInputs {
            target: path.and_then(|path| {
                if self.inline {
                    self.targets.get(path)
                } else {
                    self.targets.get(&resolved_path(path).ok()?)
                }
            }),
            configuration: &self.configuration,
            index: &self.index,
            supersession: self.supersession.as_deref(),
        }
    }
}

/// Classify every inventoried Markdown file and read the declared field from
/// each record of the declared type. Only deterministic signals assign the type,
/// so membership never depends on a model. A path through symlinks counts as the
/// file's own path does, because it can define the record's identifier. A file
/// that can't be read might be a record, so it is a gap.
fn records(
    declaration: &SupersessionDeclaration,
    config: &ScopedConfig,
    (targets, texts): (&BTreeMap<PathBuf, ArtifactRef>, &Texts),
    roots: &BTreeMap<String, PathBuf>,
    index: &ReferenceIndex,
    gaps: &mut Gaps,
) -> Result<Vec<SupersessionRecord>, String> {
    let plan = config.type_classifier(&declaration.conceptual_type)?;
    let config_root = std::fs::canonicalize(config.root())
        .map_err(|e| format!("{}: {e}", config.root().display()))?;
    let member = |path: &Path, declared: Option<&str>| {
        let signals = ArtifactSignals {
            front_matter_type: declared,
            relative_path: path.strip_prefix(&config_root).ok(),
            filename: path.file_name().and_then(|name| name.to_str()),
        };
        is_member(&plan, &signals, declaration)
    };
    // Targets with a Markdown path through symlinks, and one such path that makes
    // the target a record. Front matter outranks every path, so one is enough.
    let mut linked: BTreeMap<ArtifactRef, Option<PathBuf>> = BTreeMap::new();
    let incomplete = index.visit_symlink_paths(|target, path| {
        let Some(root) = roots.get(&target.project) else {
            return;
        };
        let path = root.join(path);
        if is_markdown(&path) {
            let known = linked.entry(target.clone()).or_default();
            if known.is_none() && member(&path, None) {
                *known = Some(path);
            }
        }
    });
    for (project, reason) in incomplete {
        gaps.add(&project, Path::new("."), reason);
    }
    let mut records = Vec::new();
    for (path, target) in targets {
        let linked = linked.get(target);
        if !is_markdown(path) && linked.is_none() {
            continue;
        }
        let source = match read_text(path, texts) {
            Ok(source) => source,
            Err(error) => {
                gaps.add(&target.project, Path::new(&target.path), error);
                continue;
            }
        };
        // Only the front matter matters here, which MDX spells the same way.
        let parsed = Document::parse_with_front_matter(&source);
        let front_matter = parsed.as_ref().ok().and_then(Document::front_matter);
        let declared = front_matter
            .and_then(|front_matter| front_matter.get("type"))
            .and_then(|node| node.as_str());
        let linked = linked.and_then(Option::as_ref);
        if !member(path, declared) && !linked.is_some_and(|path| member(path, declared)) {
            continue;
        }
        let superseded_by = match &parsed {
            Err(error) => Err(error.to_string()),
            Ok(document) => field(&source, document, &declaration.field),
        };
        records.push(SupersessionRecord {
            target: target.clone(),
            superseded_by,
        });
    }
    Ok(records)
}

fn read_text(path: &Path, texts: &Texts) -> Result<String, String> {
    match texts.get(path) {
        Some(text) => String::from_utf8(text.to_vec()).map_err(|error| error.to_string()),
        None if texts.is_inline() => Err(format!("missing fixture for {}", path.display())),
        None => std::fs::read_to_string(path).map_err(|error| error.to_string()),
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["md", "markdown", "mdx"]
            .iter()
            .any(|known| extension == *known)
    })
}

fn is_member(
    plan: &NamespacePlan,
    signals: &ArtifactSignals<'_>,
    declaration: &SupersessionDeclaration,
) -> bool {
    deterministic(plan, signals)
        .is_some_and(|facet| facet.conceptual_type == declaration.conceptual_type)
}

/// The identifier in the field, or in the only item of its list. An unquoted
/// number keeps its source spelling, so `0050` stays `0050` in messages.
fn field(
    source: &str,
    document: &Document<'_>,
    name: &str,
) -> Result<Option<ReplacementId>, String> {
    use crate::artifacts::markdown::FrontMatterValue;
    let Some(mut node) = document
        .front_matter()
        .and_then(|front_matter| front_matter.get(name))
    else {
        return Ok(None);
    };
    if let FrontMatterValue::Sequence(items) = &node.value {
        node = match items.as_slice() {
            [item] => item,
            [] => return Err(format!("front-matter field {name} is an empty list")),
            _ => {
                return Err(format!(
                    "front-matter field {name} lists {} records, but only one replacement is supported",
                    items.len()
                ));
            }
        };
    }
    match &node.value {
        FrontMatterValue::String(value) => Ok(Some(ReplacementId::Exact(value.clone()))),
        FrontMatterValue::Integer(_) => Ok(source.get(node.span.clone()).map(|written| {
            let written = written.to_owned();
            // YAML also reads `0x2` and `+2` as integers. Match those only as written.
            if written.bytes().all(|byte| byte.is_ascii_digit()) {
                ReplacementId::Number(written)
            } else {
                ReplacementId::Exact(written)
            }
        })),
        _ => Err(format!(
            "front-matter field {name} must be a string, a whole number, or a list with one of them"
        )),
    }
}

/// Entries of the declared projects that could not be inventoried, sorted so
/// that the report does not depend on directory order.
#[derive(Default)]
struct Gaps(BTreeSet<String>);

impl Gaps {
    fn add(&mut self, project: &str, entry: &Path, reason: impl std::fmt::Display) {
        self.0
            .insert(format!("{project}:{}: {reason}", entry.display()));
    }

    fn message(&self) -> Option<String> {
        let first = self.0.first()?;
        Some(match self.0.len() - 1 {
            0 => first.clone(),
            1 => format!("{first} (and 1 more entry)"),
            more => format!("{first} (and {more} more entries)"),
        })
    }
}

/// The entry that stopped the walker, if the error names one.
fn walk_error_path(error: &ignore::Error) -> Option<&Path> {
    match error {
        ignore::Error::WithPath { path, err } => walk_error_path(err).or(Some(path)),
        ignore::Error::WithDepth { err, .. } => walk_error_path(err),
        _ => None,
    }
}

/// The operating system's error, because the walker's message repeats the
/// absolute path.
fn walk_error_reason(error: &ignore::Error) -> String {
    use std::error::Error as _;
    match error.io_error() {
        Some(io) => io
            .source()
            .map_or_else(|| io.to_string(), ToString::to_string),
        None => error.to_string(),
    }
}

const OUTSIDE: &str = "leads outside the project root";

/// Path components to read while resolving one broken symlink.
const MAX_COMPONENTS: usize = 10_000;

/// One project's walk. It continues past an entry that it can't inventory, so
/// the gaps cover the whole root.
struct Walk<'a> {
    project: &'a Project,
    root: &'a Path,
    targets: &'a mut BTreeMap<PathBuf, ArtifactRef>,
    gaps: &'a mut Gaps,
    /// Every directory visited, including the root.
    directories: BTreeSet<PathBuf>,
    /// Project-relative paths of the symlinks found, by location. They are
    /// resolved after the walk, when every path in the inventory is known.
    symlinks: BTreeMap<PathBuf, String>,
}

impl Walk<'_> {
    fn populate(&mut self, texts: &Texts) -> Result<(), String> {
        if !texts.is_inline() {
            if self.project.gitignore {
                self.collect_unignored()?;
            } else {
                self.collect(self.root)?;
            }
        }
        self.collect_texts(texts)
    }

    fn collect(&mut self, directory: &Path) -> Result<(), String> {
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.gap(directory, error);
                return Ok(());
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.gap(directory, error);
                    continue;
                }
            };
            if entry.file_name() == ".git" {
                continue;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    self.collect(&path)?;
                    self.directories.insert(path);
                }
                Ok(kind) => self.entry(&path, kind)?,
                Err(error) => self.gap(&path, error),
            }
        }
        Ok(())
    }

    /// Add fixture paths or supplement the checkout with unsaved files.
    fn collect_texts(&mut self, texts: &Texts) -> Result<(), String> {
        for path in texts.paths() {
            let Ok(relative) = path.strip_prefix(self.root) else {
                continue;
            };
            let in_git = relative.components().any(|part| part.as_os_str() == ".git");
            if in_git || (!texts.is_inline() && path.exists()) {
                continue;
            }
            let below = |directory: &&Path| directory.starts_with(self.root);
            let directories = path.ancestors().skip(1).take_while(below);
            self.directories.extend(directories.map(Path::to_path_buf));
            if let Some(relative) = self.relative(&path)? {
                self.file(&path, relative)?;
            }
        }
        Ok(())
    }

    /// Walk the root honoring only `.gitignore` files inside it. Parent directories,
    /// global excludes, and `.git/info/exclude` vary by checkout, so they never
    /// change the inventory.
    fn collect_unignored(&mut self) -> Result<(), String> {
        let walker = ignore::WalkBuilder::new(self.root)
            .standard_filters(false)
            .git_ignore(true)
            .require_git(false)
            .parents(false)
            .filter_entry(|entry| entry.file_name() != ".git")
            .build();
        for entry in walker {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    let path = walk_error_path(&error).unwrap_or(self.root);
                    self.gap(path, walk_error_reason(&error));
                    continue;
                }
            };
            match entry.file_type() {
                Some(kind) if kind.is_dir() => {
                    self.ignore_file(entry.path());
                    self.directories.insert(entry.into_path());
                }
                Some(kind) => self.entry(entry.path(), kind)?,
                None => self.gap(entry.path(), "unknown file type"),
            }
        }
        Ok(())
    }

    /// Record a `.gitignore` that can't be read. The walker drops that error and
    /// then yields the files that the rules would leave out. Git doesn't read a
    /// `.gitignore` that is a symlink, but the walker does.
    fn ignore_file(&mut self, directory: &Path) {
        let path = directory.join(".gitignore");
        if path.is_symlink() && path.is_file() {
            self.gap(&path, "Git doesn't read a .gitignore that is a symlink");
            return;
        }
        if let Err(error) = std::fs::read_to_string(&path)
            && error.kind() != std::io::ErrorKind::NotFound
            && !path.is_dir()
            // The walker reports a directory that it can't read.
            && std::fs::read_dir(directory).is_ok()
        {
            self.gap(&path, error);
        }
    }

    /// Inventory one entry that is not a directory.
    fn entry(&mut self, path: &Path, kind: std::fs::FileType) -> Result<(), String> {
        if !kind.is_file() && !kind.is_symlink() {
            self.gap(
                path,
                "reference inventory supports only regular files, directories, and symlinks",
            );
            return Ok(());
        }
        let Some(relative) = self.relative(path)? else {
            return Ok(());
        };
        if kind.is_symlink() {
            self.symlinks.insert(path.to_path_buf(), relative);
            return Ok(());
        }
        self.file(path, relative)
    }

    /// The name of a path in the inventory, or `None` after noting why it can't have one.
    fn relative(&mut self, path: &Path) -> Result<Option<String>, String> {
        let relative = path.strip_prefix(self.root).map_err(|e| e.to_string())?;
        let Some(relative) = relative.to_str() else {
            self.gap(path, "reference paths must be UTF-8");
            return Ok(None);
        };
        let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
        if relative.contains('\\') {
            self.gap(path, "reference paths must not contain backslashes");
            return Ok(None);
        }
        Ok(Some(relative))
    }

    fn file(&mut self, path: &Path, relative: String) -> Result<(), String> {
        let target = ArtifactRef {
            project: self.project.name.clone(),
            path: relative,
            revision: self.project.revision.clone(),
        };
        if self.targets.insert(path.to_path_buf(), target).is_some() {
            return Err(format!("overlapping reference roots at {}", path.display()));
        }
        Ok(())
    }

    /// Resolve the symlinks that the walk found. One that leads to a path
    /// outside the inventory affects only the references that use it.
    fn symlinks(&self) -> Vec<Symlink> {
        self.symlinks
            .iter()
            .map(|(location, path)| Symlink {
                project: self.project.name.clone(),
                path: path.clone(),
                target: self.follow(location),
            })
            .collect()
    }

    fn follow(&self, symlink: &Path) -> SymlinkTarget {
        let unfollowed = |reason: String, may_hold_files| SymlinkTarget::Unfollowed {
            reason,
            may_hold_files,
        };
        let target = match std::fs::canonicalize(symlink) {
            Ok(target) => target,
            Err(error) => {
                // A path missing inside the root, or a cycle, has nothing below it.
                // Another checkout might have a path that is missing outside.
                return match error.kind() {
                    kind if kind != ErrorKind::PermissionDenied && self.stops_outside(symlink) => {
                        unfollowed(OUTSIDE.into(), true)
                    }
                    ErrorKind::NotFound => unfollowed("leads to a missing path".into(), false),
                    kind => unfollowed(
                        format!("can't be followed: {error}"),
                        kind == ErrorKind::PermissionDenied,
                    ),
                };
            }
        };
        let Ok(relative) = target.strip_prefix(self.root) else {
            return unfollowed(OUTSIDE.into(), !target.is_file());
        };
        if let Some(file) = self.targets.get(&target) {
            return SymlinkTarget::Path(file.path.clone());
        }
        match relative.to_str() {
            Some(relative) if self.directories.contains(&target) => {
                let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
                if relative.contains('\\') {
                    // Any file below it is a gap.
                    return unfollowed("leads to a path with a backslash".into(), false);
                }
                SymlinkTarget::Path(relative)
            }
            // Files in a directory might define identifiers. A file can define only
            // the one in the symlink's own path, which is unavailable.
            _ => unfollowed(
                "leads to a path that the inventory leaves out".into(),
                !target.is_file(),
            ),
        }
    }

    /// Whether a symlink that doesn't resolve stops outside the root, at a missing
    /// path or in a cycle. Resolves one component at a time, because
    /// `canonicalize` doesn't say where it stopped.
    fn stops_outside(&self, symlink: &Path) -> bool {
        let mut resolved = PathBuf::new();
        let mut rest: Vec<PathBuf> = vec![symlink.into()];
        let mut left = false;
        // A cycle never ends.
        for _ in 0..MAX_COMPONENTS {
            let Some(next) = rest.pop() else {
                return false;
            };
            let mut components = next.components();
            let Some(component) = components.next() else {
                continue;
            };
            rest.push(components.as_path().into());
            match component {
                Component::ParentDir => {
                    resolved.pop();
                    continue;
                }
                Component::CurDir => continue,
                component => resolved.push(component),
            }
            if let Ok(target) = std::fs::read_link(&resolved) {
                left |= !resolved.starts_with(self.root);
                resolved.pop();
                rest.push(target);
            } else if std::fs::symlink_metadata(&resolved).is_err() {
                return !resolved.starts_with(self.root);
            }
        }
        left
    }

    fn gap(&mut self, path: &Path, reason: impl std::fmt::Display) {
        let relative = path
            .strip_prefix(self.root)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        self.gaps.add(&self.project.name, relative, reason);
    }
}
