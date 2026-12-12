//! Load local project inventories for reference checks and project relationships.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use omnicaliber_core::{
    artifacts::markdown::Document,
    classify::{ArtifactSignals, deterministic},
    config::{NamespacePlan, ScopedConfig},
    execution::views::ProjectInputs,
    references::{ArtifactRef, Inventory, ReferenceIndex, ReferenceType, Scope},
    relationships::supersession::{
        SupersessionDeclaration, SupersessionOverlay, SupersessionRecord,
    },
};
use serde::Deserialize;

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
}

pub(crate) struct ReferenceInputs {
    index: ReferenceIndex,
    targets: BTreeMap<PathBuf, ArtifactRef>,
    supersession: Option<SupersessionOverlay>,
}

impl ReferenceInputs {
    /// Inventory the declared projects. A supersession declaration also reads
    /// the front matter of every Markdown file the configuration's deterministic
    /// facet signals assign the declared type.
    pub(crate) fn read(path: &Path, config: &ScopedConfig) -> Result<Self, String> {
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let inputs: Inputs =
            serde_json::from_str(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        let mut targets = BTreeMap::new();
        let mut scopes = Vec::new();
        let mut roots: Vec<PathBuf> = Vec::new();
        for project in inputs.projects {
            let root = std::fs::canonicalize(base.join(&project.root))
                .map_err(|e| format!("{}: {e}", project.root.display()))?;
            if !root.is_dir() {
                return Err(format!(
                    "{}: reference root must be a directory",
                    root.display()
                ));
            }
            if roots
                .iter()
                .any(|other| root.starts_with(other) || other.starts_with(&root))
            {
                return Err(format!("overlapping reference root: {}", root.display()));
            }
            roots.push(root.clone());
            if project.gitignore {
                collect_unignored(&project, &root, &mut targets)?;
            } else {
                collect(&project, &root, &root, &mut targets)?;
            }
            scopes.push(Scope {
                name: project.name,
                complete: true,
            });
        }
        let index = ReferenceIndex::new(Inventory {
            projects: scopes,
            targets: targets.values().cloned().collect(),
            reference_types: inputs.reference_types,
        })?;
        let supersession = inputs
            .supersession
            .map(|declaration| {
                let records = records(&declaration, config, &targets)?;
                Ok::<_, String>(SupersessionOverlay::build(
                    records,
                    &declaration.reference_type,
                    &index,
                ))
            })
            .transpose()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self {
            index,
            targets,
            supersession,
        })
    }

    /// The inventory and this input's place in it; core extracts the
    /// references from the input's Markdown view.
    pub(crate) fn project(&self, path: &Path) -> ProjectInputs<'_> {
        ProjectInputs {
            target: std::fs::canonicalize(path)
                .ok()
                .and_then(|path| self.targets.get(&path)),
            index: &self.index,
            supersession: self.supersession.as_ref(),
        }
    }
}

/// Classify every inventoried Markdown file and read the declared field from
/// each record of the declared type. Only deterministic signals assign the type,
/// so membership never depends on a model.
fn records(
    declaration: &SupersessionDeclaration,
    config: &ScopedConfig,
    targets: &BTreeMap<PathBuf, ArtifactRef>,
) -> Result<Vec<SupersessionRecord>, String> {
    let plan = config.type_classifier(&declaration.conceptual_type)?;
    let config_root = std::fs::canonicalize(config.root())
        .map_err(|e| format!("{}: {e}", config.root().display()))?;
    let mut records = Vec::new();
    for (path, target) in targets {
        if !path
            .extension()
            .is_some_and(|extension| extension == "md" || extension == "markdown")
        {
            continue;
        }
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = Document::parse_with_front_matter(&source);
        let front_matter = parsed.as_ref().ok().and_then(Document::front_matter);
        let declared = front_matter
            .and_then(|front_matter| front_matter.get("type"))
            .and_then(|node| node.as_str());
        let signals = ArtifactSignals {
            front_matter_type: declared,
            relative_path: path.strip_prefix(&config_root).ok(),
            filename: path.file_name().and_then(|name| name.to_str()),
        };
        if !is_member(&plan, &signals, declaration) {
            continue;
        }
        let superseded_by = match &parsed {
            Err(error) => Err(format!("invalid front matter: {error}")),
            Ok(document) => field(&source, document, &declaration.field),
        };
        records.push(SupersessionRecord {
            target: target.clone(),
            superseded_by,
        });
    }
    Ok(records)
}

fn is_member(
    plan: &NamespacePlan,
    signals: &ArtifactSignals<'_>,
    declaration: &SupersessionDeclaration,
) -> bool {
    deterministic(plan, signals)
        .is_some_and(|facet| facet.conceptual_type == declaration.conceptual_type)
}

/// The field's identifier as written. An unquoted number keeps its source
/// spelling, so `0050` stays `0050` rather than becoming `50`.
fn field(source: &str, document: &Document<'_>, name: &str) -> Result<Option<String>, String> {
    use omnicaliber_core::artifacts::markdown::FrontMatterValue;
    let Some(node) = document
        .front_matter()
        .and_then(|front_matter| front_matter.get(name))
    else {
        return Ok(None);
    };
    match &node.value {
        FrontMatterValue::String(value) => Ok(Some(value.clone())),
        FrontMatterValue::Integer(_) => Ok(source.get(node.span.clone()).map(str::to_owned)),
        _ => Err(format!(
            "front-matter field {name} must be a string or number"
        )),
    }
}

fn collect(
    project: &Project,
    root: &Path,
    directory: &Path,
    targets: &mut BTreeMap<PathBuf, ArtifactRef>,
) -> Result<(), String> {
    let entries =
        std::fs::read_dir(directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name() == ".git" {
            continue;
        }
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_dir() {
            collect(project, root, &path, targets)?;
        } else if kind.is_file() {
            insert(project, root, &path, targets)?;
        } else {
            return Err(unsupported(&path));
        }
    }
    Ok(())
}

/// Walk the root honoring only `.gitignore` files inside it. Parent directories,
/// global excludes, and `.git/info/exclude` vary by checkout, so they never
/// change the inventory.
fn collect_unignored(
    project: &Project,
    root: &Path,
    targets: &mut BTreeMap<PathBuf, ArtifactRef>,
) -> Result<(), String> {
    let walker = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .git_ignore(true)
        .require_git(false)
        .parents(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    for entry in walker {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .ok_or_else(|| format!("{}: unknown file type", path.display()))?;
        if kind.is_dir() {
            continue;
        }
        if kind.is_file() {
            insert(project, root, path, targets)?;
        } else {
            return Err(unsupported(path));
        }
    }
    Ok(())
}

fn insert(
    project: &Project,
    root: &Path,
    path: &Path,
    targets: &mut BTreeMap<PathBuf, ArtifactRef>,
) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|e| e.to_string())?
        .to_str()
        .ok_or("reference paths must be UTF-8")?
        .replace(std::path::MAIN_SEPARATOR, "/");
    let target = ArtifactRef {
        project: project.name.clone(),
        path: relative,
        revision: project.revision.clone(),
    };
    if targets.insert(path.to_path_buf(), target).is_some() {
        return Err(format!("overlapping reference roots at {}", path.display()));
    }
    Ok(())
}

fn unsupported(path: &Path) -> String {
    format!(
        "{}: reference inventory requires regular files and directories; symlinks are unsupported",
        path.display()
    )
}
