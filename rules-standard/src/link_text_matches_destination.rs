//! Compare identifiers in link text with the resolved file's identifier.
use std::{collections::BTreeSet, sync::Arc};

use omnicaliber_core::{
    artifacts::markdown::{Document, NodeKind},
    execution::{
        Finding, ProjectRelationships, RelatedLocation, rule_executor::PreparedProjectRelationships,
    },
    finding_management::suppressions::Suppressions,
    references::{ReferenceKind, Resolution, capture_regex, defined, local_destination},
    rule_definition::{Metadata, RuleDefinition},
    rule_id::RuleId,
    rules::CheckResult,
};
use regex::Regex;

const ID: &str = "omnicaliber/link-text-matches-destination";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    #[schemars(length(min = 1))]
    patterns: Vec<Pair>,
    #[serde(skip)]
    compiled: Vec<Pattern>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pair {
    name: String,
    label: String,
    destination: String,
}

#[derive(Clone)]
struct Pattern {
    name: String,
    label: Regex,
    destination: Regex,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Link each identifier to the file that defines it.");
    type Options = Options;
    type Prepared = PreparedProjectRelationships;
    fn metadata() -> Metadata {
        Metadata {
            id: RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Check that identifiers in local Markdown link text agree with the destination path.",
                rationale: "After renumbering, a citation can name one decision and open another even when both exist.",
                fix: "Correct the identifier in the link text or point the link to the file for that identifier.",
                limitations: &[
                    "Set patterns to named pairs of label and destination regular expressions. Each needs an id capture. Every captured label ID must match the ID in the resolved project path, including case and leading zeros.",
                    "Requires project inputs. Enable omnicaliber/references-exist to check missing files, fragments and ambiguous symbolic definitions. This rule checks file identity independently of fragments.",
                    "External links, images and raw HTML are outside the check. Matching IDs cannot detect reuse of a historical number.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::ProjectFiles,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        if options.patterns.is_empty() {
            return Err("patterns must contain at least one pair".into());
        }
        let mut names = BTreeSet::new();
        options.compiled = options
            .patterns
            .iter()
            .map(|pair| {
                if pair.name.trim().is_empty() || !names.insert(&pair.name) {
                    return Err("pattern names must be nonempty and unique".into());
                }
                Ok(Pattern {
                    name: pair.name.clone(),
                    label: capture_regex(&pair.label)
                        .map_err(|e| format!("{} label: {e}", pair.name))?,
                    destination: capture_regex(&pair.destination)
                        .map_err(|e| format!("{} destination: {e}", pair.name))?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(())
    }

    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProjectRelationships(Arc::new(
            move |document, project, suppressions| {
                check(document, project, suppressions, &options.compiled)
            },
        )))
    }
}

fn link_text(document: &Document<'_>, index: usize) -> String {
    let mut label = String::new();
    for child in document.descendants_if(index, |node| !matches!(node.kind(), NodeKind::Image(_))) {
        match child.kind() {
            NodeKind::Text(text) | NodeKind::Code(text) => label.push_str(text),
            NodeKind::HardBreak | NodeKind::SoftBreak | NodeKind::Image(_) => label.push(' '),
            _ => {}
        }
    }
    label
}

impl Pattern {
    fn claims<'a>(&self, label: &'a str) -> BTreeSet<&'a str> {
        self.label
            .captures_iter(label)
            .filter_map(|c| c.name("id"))
            .filter(|id| !id.is_empty())
            .map(|id| id.as_str())
            .collect()
    }
}

fn check(
    document: &Document<'_>,
    project: ProjectRelationships<'_>,
    suppressions: &Suppressions,
    patterns: &[Pattern],
) -> CheckResult {
    let mut report = CheckResult::default();
    for (index, node) in document.nodes().iter().enumerate() {
        let NodeKind::Link(link) = node.kind() else {
            continue;
        };
        let Some(destination) = local_destination(link) else {
            continue;
        };
        let span = node.span();
        let label = link_text(document, index);
        let claims: Vec<_> = patterns
            .iter()
            .map(|pattern| (pattern, pattern.claims(&label)))
            .filter(|(_, ids)| !ids.is_empty())
            .collect();
        if claims.is_empty() {
            continue;
        }
        let path = destination.split('#').next().unwrap_or_default();
        let (path, artifact) = match project
            .resolver
            .resolve(&ReferenceKind::File(path.into()), project.from)
        {
            Resolution::Resolved(file) => (file.path.clone(), Some(file)),
            Resolution::Directory { path, .. } => (path, None),
            Resolution::Missing(_) | Resolution::MissingFragment(_) => continue,
            Resolution::Unavailable(reason) => {
                report
                    .errors
                    .push(format!("link at byte {}: {reason}", span.start).into());
                continue;
            }
            Resolution::Ambiguous(_) => {
                report
                    .errors
                    .push(format!("ambiguous link at byte {}", span.start).into());
                continue;
            }
        };
        for (pattern, ids) in claims {
            let actual = match artifact
                .as_ref()
                .map_or(Ok(None), |_| defined(&pattern.destination, &path))
            {
                Ok(id) => id,
                Err(reason) => {
                    report
                        .errors
                        .push(format!("{} at {path}: {reason}", pattern.name).into());
                    continue;
                }
            };
            for id in ids {
                let (code, detail) = match &actual {
                    Some(found) if found == id => continue,
                    Some(found) => ("id-mismatch", format!("{path} defines {found}")),
                    None => (
                        "wrong-destination",
                        format!("{path} does not match the expected file pattern"),
                    ),
                };
                if suppressions.suppressed(document, ID, span.start) {
                    continue;
                }
                report.findings.push(Finding {
                    rule_id: RuleId::from_static(ID),
                    finding_code: Some(code.into()),
                    reference_type: Some(pattern.name.clone()),
                    structured: None,
                    message: format!(
                        "{} link text names {id}, but {detail}. Correct the text or destination.",
                        pattern.name
                    ),
                    span: span.clone(),
                    related: artifact
                        .iter()
                        .map(|file| RelatedLocation::CrossArtifact {
                            artifact: file.clone(),
                            anchor: None,
                        })
                        .collect(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                });
            }
        }
    }
    omnicaliber_core::execution::order_findings(&mut report.findings);
    report
}

#[test]
fn reject_empty_duplicate_or_unusable_patterns() {
    let pair = Pair {
        name: "decision".into(),
        label: "ADR-(?<id>[0-9]+)".into(),
        destination: "^docs/(?<id>[0-9]+)".into(),
    };
    for patterns in [
        vec![],
        vec![pair.clone(), pair.clone()],
        vec![Pair {
            name: " ".into(),
            ..pair.clone()
        }],
        vec![Pair {
            label: "ADR-".into(),
            ..pair.clone()
        }],
        vec![Pair {
            destination: "(".into(),
            ..pair
        }],
    ] {
        assert!(
            Definition::validate(&mut Options {
                patterns,
                compiled: vec![],
            })
            .is_err()
        );
    }
}
