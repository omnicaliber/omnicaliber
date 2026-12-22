//! Definition and configuration for `omnicaliber/pdf-unapplied-redaction`.
use omnicaliber_core::execution::rule_executor::PreparedPdf;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Apply the marked redactions and save a redacted copy before sharing the PDF.");
    type Options = Options;
    type Prepared = PreparedPdf;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/pdf-unapplied-redaction",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A redaction annotation is still marked on a page rather than applied.",
                rationale: "Marking a region for redaction does not remove anything; the sensitive content stays in the file until the redaction is applied.",
                fix: "Apply (burn in) every redaction before publishing so the marked content is actually removed.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Pdf,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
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
            crate::evaluation::pdf::PdfRule::UnappliedRedaction,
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
