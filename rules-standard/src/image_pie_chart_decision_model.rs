//! Definition and configuration for `omnicaliber/image-pie-chart-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedImagePixels;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Use a bar chart when readers need to compare values precisely.");
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/image-pie-chart-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model warns when the PNG primarily shows a pie or doughnut chart.",
                rationale: "Readers can compare values more precisely when bars share a baseline.",
                fix: "Consider a bar chart for precise comparisons. A pie chart can suit a simple part-to-whole comparison.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::ImagePixels,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: Some(0.8),
            supports_confidence_threshold: true,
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
        Ok(crate::evaluation::visual::image_pie_chart())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
