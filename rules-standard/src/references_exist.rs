//! Definition and configuration for `omnicaliber/references-exist`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedProjectRelationships;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

/// Rule ID shared by the definition and its evaluator.
pub(crate) const ID: &str = "omnicaliber/references-exist";

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    type Options = Options;
    type Prepared = PreparedProjectRelationships;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A local link or symbolic reference names a file or identifier that the project inventory does not contain, or that several of its files define.",
                rationale: "A reference to a missing or renamed file or record sends readers nowhere. An identifier that several files define leaves readers to guess which one was meant.",
                fix: "Point the reference at a file or identifier that exists, or create the target. For an ambiguous identifier, rename one of the definitions so each identifier names one file.",
                limitations: &[
                    "The rule needs project inputs that contain the checked document: the configuration's project key or --project. Without them it reports an execution failure rather than passing. Editor (LSP) diagnostics skip it, like other rules that need an asynchronous host service.",
                    "References are what the Markdown parser and configured reference types find in Markdown documents and in code comment bodies: inline, reference-style, and image links, and symbolic references. Links written as raw HTML, and references in other formats, are not extracted.",
                    "Remote URLs are outside the check; omnicaliber/url-reachability covers them. A link fragment on an existing file is an execution failure, because fragments are not validated.",
                    "A project that the inventory does not declare, or declares incomplete, cannot prove that a target is missing, so such references are execution failures.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            requires_provider: true,
            needs_decision_model: false,
            requires_web_grounding: false,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: true,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProjectRelationships(Arc::new(
            |document, project, suppressions| {
                omnicaliber_core::rules::references::check_references(
                    ID,
                    document,
                    project.from,
                    project.references.occurrences(),
                    project.resolver,
                    suppressions,
                )
            },
        )))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
