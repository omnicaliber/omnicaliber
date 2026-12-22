//! Definition and configuration for `omnicaliber/pdf-title-required`.
use omnicaliber_core::execution::rule_executor::PreparedPdf;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    type Options = Options;
    type Prepared = PreparedPdf;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/pdf-title-required"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "The document Info metadata has no nonblank title.",
                rationale: "The title labels the document for accessibility tools, window tabs, and search results; a missing one degrades all three.",
                fix: "Set a nonblank title in the document Info metadata. An XMP-only title does not satisfy this rule.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Pdf,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Info,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::pdf(
            crate::evaluation::pdf::PdfRule::TitleRequired,
        ))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
