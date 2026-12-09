//! Load local project inventories for the optional CLI reference check.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use omnicaliber_core::{
    Document,
    references::{Inventory, Reference, ReferenceIndex, ReferenceType, Scope, Target},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    projects: Vec<Project>,
    #[serde(default)]
    reference_types: Vec<ReferenceType>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    name: String,
    root: PathBuf,
    revision: String,
}

pub(crate) struct ReferenceInputs {
    index: ReferenceIndex,
    targets: BTreeMap<PathBuf, Target>,
}

impl ReferenceInputs {
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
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
            collect(&project, &root, &root, &mut targets)?;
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
        Ok(Self { index, targets })
    }

    pub(crate) fn prepare(
        &self,
        path: &Path,
        document: &Document<'_>,
    ) -> Result<(&Target, Vec<Reference>, &ReferenceIndex), String> {
        let target = std::fs::canonicalize(path)
            .ok()
            .and_then(|path| self.targets.get(&path))
            .ok_or("input is outside the declared reference projects")?;
        Ok((target, self.index.extract(document), &self.index))
    }
}

fn collect(
    project: &Project,
    root: &Path,
    directory: &Path,
    targets: &mut BTreeMap<PathBuf, Target>,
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
            let relative = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("reference paths must be UTF-8")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            let target = Target {
                project: project.name.clone(),
                path: relative,
                revision: project.revision.clone(),
            };
            if targets.insert(path.clone(), target).is_some() {
                return Err(format!("overlapping reference roots at {}", path.display()));
            }
        } else {
            return Err(format!(
                "{}: reference inventory requires regular files and directories; symlinks are unsupported",
                path.display()
            ));
        }
    }
    Ok(())
}
