//! Definition and configuration for `omnicaliber/stale-adr-reference`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedProjectRelationships;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

/// Rule ID shared by the definition and its evaluator.
pub(crate) const ID: &str = "omnicaliber/stale-adr-reference";

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Cite the current decision when an earlier one has been superseded.");
    type Options = Options;
    type Prepared = PreparedProjectRelationships;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A link or symbolic reference names a record that another record wholly supersedes.",
                rationale: "A reference to a superseded decision sends readers to a choice the project no longer follows.",
                fix: "Link the current record that the finding names. Records and their replacement field are declared in the project inputs' supersession section and assigned a type by deterministic facet signals.",
                limitations: &[
                    "Only whole supersession counts. A record is superseded only when its declared replacement field names another record, so a reference to a record that another replaced in part, as stated in prose, passes.",
                    "Records are the Markdown files that deterministic facet signals (front-matter type, path, or filename) assign the declared type. Model classification is never consulted, so a record those signals miss is not checked.",
                    "The rule needs project inputs that declare supersession and contain the checked document: the configuration's project key or --project. Without them it reports an execution failure rather than passing. Editor (LSP) diagnostics skip it, like other rules that need an asynchronous host service.",
                    "A replacement field that does not name exactly one record of the type is an execution failure for every reference that reaches that record, and goes unreported while nothing references it. A reference that could name several targets, one of them a record, is also an execution failure. A supersession cycle or fork is reported as a malformed chain.",
                    "A superseding record usually links the record it replaces, and an index lists every record. Those links are reported like any other, so a project that keeps them disables the rule for those files; this repository disables it for docs/decisions/.",
                    "References are what the Markdown parser and configured reference types find: inline, reference-style, and image links, and symbolic references. In MDX, references in JavaScript comments are not checked. Links written as raw HTML are not checked, a link's fragment does not change which record it names, and a document's links to itself are never stale.",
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
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "3".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProjectRelationships(Arc::new(
            crate::evaluation::supersession::check,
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
