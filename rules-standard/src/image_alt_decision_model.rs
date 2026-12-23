//! Definition and configuration for `omnicaliber/image-alt-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedWebsite;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Describe what the image conveys in context. For a linked image, explain the destination or action.",
    );
    type Options = Options;
    type Prepared = PreparedWebsite;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/image-alt-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A nonempty image alternative contradicts the displayed image or its page function.",
                rationale: "Presence checks cannot detect an alternative that describes an unrelated image. Captured pixels and local page context supply the required evidence.",
                fix: "Review the captured image and its purpose, then correct the alternative. Uncertain comparisons require human review; no automatic rewrite is supplied.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::ImageAlt,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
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
        Ok(crate::evaluation::visual::image_alternatives())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
