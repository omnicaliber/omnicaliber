//! Definition and configuration for `omnicaliber/image-visual-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedImagePixels;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Check the final image at its display size for clipped or overlapping text and anatomical errors.",
    );
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/image-visual-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model reviews PNG pixels for overlapping text, clipped text, or malformed anatomy.",
                rationale: "These are visible defects in generated or captured images that OCR and markup checks cannot see.",
                fix: "Regenerate or edit the image to remove the flagged defect. This is an experimental review threshold.",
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
        Ok(crate::evaluation::visual::image())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
