//! Resolve Markdown links against one snapshot of the browser queue.
use std::collections::BTreeMap;

use omnicaliber_core::{
    artifacts::{evidence::Snapshot, markdown::Document},
    cancellation::Cancellation,
    execution::{ProjectRelationships, Services, lint_document, run_results::RunReport},
    references::{
        ArtifactRef, HeadingAnchors, Inventory, ReferenceIndex, ReferenceKind, ReferenceOverlay,
        ReferenceResolver, Resolution, Scope, SiteRoute, TargetSource,
    },
    rule_services::RuleService,
    rules::Rule,
};

use super::{MAX_BYTES, RunOptions};

/// Scope and path information for one file in a browser project.
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Project {
    /// Only self-contained projects can establish missing pages.
    pub complete: bool,
    /// Published Markdown routes require a complete project.
    pub site_routes: Vec<SiteRoute>,
    /// Paths and snapshot IDs of binary files. Only existence can be checked.
    pub binary_files: BTreeMap<String, String>,
    /// The referring path occurred more than once in the selection.
    pub duplicate: bool,
}

struct Files(BTreeMap<String, String>);

impl TargetSource for Files {
    fn read(&self, target: &ArtifactRef) -> Result<String, String> {
        self.0
            .get(&target.path)
            .cloned()
            .ok_or_else(|| format!("Add {} to the queue.", target.path))
    }
}

fn target(path: &str, source: &str) -> ArtifactRef {
    ArtifactRef {
        project: "queue".into(),
        path: path.into(),
        revision: Snapshot::new(source.as_bytes()).digest().into(),
    }
}

struct Queue {
    index: ReferenceIndex,
    from: ArtifactRef,
    complete: bool,
}

impl Queue {
    fn new(options: &RunOptions, source: &str) -> Result<Self, String> {
        let path = options
            .path
            .as_deref()
            .ok_or("Reference checks need a file path.")?;
        let project = options.project.as_ref();
        if project.is_some_and(|p| p.duplicate) {
            return Err(format!(
                "Duplicate path {path}. Load one copy of this file."
            ));
        }
        let complete = project.is_some_and(|p| p.complete);
        let site_routes = project.map_or_else(Vec::new, |p| p.site_routes.clone());
        if !complete && !site_routes.is_empty() {
            return Err(
                "Site routes need a complete project to distinguish pages from directory indexes."
                    .into(),
            );
        }
        let from = target(path, source);
        let mut targets = vec![from.clone()];
        for (name, text) in &options.files {
            if text.len() > MAX_BYTES {
                return Err(format!("{name} exceeds the 256 KiB UTF-8 limit"));
            }
            targets.push(target(name, text));
        }
        if let Some(project) = project {
            targets.extend(
                project
                    .binary_files
                    .iter()
                    .map(|(path, revision)| ArtifactRef {
                        project: from.project.clone(),
                        path: path.clone(),
                        revision: revision.clone(),
                    }),
            );
        }
        // The queue enumerates its own paths completely. For uploads, the
        // resolver below withholds conclusions about paths outside that set.
        let index = ReferenceIndex::new(Inventory {
            projects: vec![Scope {
                name: from.project.clone(),
                complete: true,
                heading_anchors: Some(HeadingAnchors::Gfm),
                line_links: false,
                site_routes,
            }],
            targets,
            symlinks: vec![],
            reference_types: vec![],
        })?
        .with_source(Box::new(Files(options.files.clone())));
        Ok(Self {
            index,
            from,
            complete,
        })
    }
}

struct LoadedPaths<'a> {
    resolver: &'a dyn ReferenceResolver,
    complete: bool,
}

impl ReferenceResolver for LoadedPaths<'_> {
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution {
        match self.resolver.resolve(reference, from) {
            Resolution::Missing(path) if !self.complete => {
                // A root escape has no inventory path. Loading more files cannot fix it.
                let Some(name) = path.strip_prefix("queue:") else {
                    return Resolution::Missing(path);
                };
                Resolution::Unavailable(format!("Add {name} to the queue to check this link."))
            }
            result => result,
        }
    }
}

fn needed(rules: &[Rule]) -> bool {
    rules
        .iter()
        .any(|rule| rule.metadata().needs(RuleService::ProjectFiles))
}

pub(super) async fn lint(
    document: &Document<'_>,
    rules: &[Rule],
    options: &RunOptions,
    services: Services<'_>,
    cancel: &Cancellation,
) -> RunReport {
    if !needed(rules) {
        return if services.provider.is_some() {
            lint_document(document, rules, services, cancel).await
        } else {
            omnicaliber_core::execution::lint_document_sync(document, rules)
        };
    }
    let queue = Queue::new(options, document.source());
    let (references, within, resolver);
    let project = match &queue {
        Ok(queue) => {
            let from = &queue.from;
            references =
                ReferenceOverlay::new(document.source(), queue.index.extract(document, from));
            within = queue.index.within(from, document.source());
            resolver = LoadedPaths {
                resolver: &within,
                complete: queue.complete,
            };
            Ok(ProjectRelationships {
                from,
                references: &references,
                resolver: &resolver,
                supersession: None,
            })
        }
        Err(reason) => Err(reason.as_str()),
    };
    lint_document(
        document,
        rules,
        Services {
            project: Some(project),
            ..services
        },
        cancel,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_json;

    const CONFIG: &str =
        r#"{"rules":{"omnicaliber/references-exist":{},"omnicaliber/no-em-dash":{}}}"#;

    #[test]
    fn partial_queue_resolves_relative_paths_and_preserves_unknowns() -> Result<(), String> {
        let options = RunOptions {
            path: Some("docs/guide.md".into()),
            files: BTreeMap::from([("install notes.md".into(), "# Setup".into())]),
            ..RunOptions::default()
        };
        let result = lint_json(
            "[OK](../install%20notes.md#setup) [Old](../install%20notes.md#start) [More](other.md)",
            CONFIG,
            &options,
        )?;
        assert_eq!(
            result["findings"].as_array().map(Vec::len),
            Some(1),
            "{result}"
        );
        assert_eq!(result["findings"][0]["finding_code"], "missing-fragment");
        assert!(
            result["errors"].to_string().contains("Add docs/other.md"),
            "{result}"
        );
        Ok(())
    }

    #[test]
    fn invalid_inventory_fails_only_project_checks() -> Result<(), String> {
        let options = RunOptions {
            path: Some("README.md".into()),
            files: BTreeMap::from([("README.md".into(), "# Another".into())]),
            ..RunOptions::default()
        };
        let result = lint_json("See [it](other.md) — here.", CONFIG, &options)?;
        assert_eq!(
            result["findings"][0]["rule_id"], "omnicaliber/no-em-dash",
            "{result}"
        );
        assert!(
            result["errors"]
                .to_string()
                .contains("duplicate target path"),
            "{result}"
        );
        Ok(())
    }
}
