//! Definition and configuration for `omnicaliber/svg-aspect-ratio`.
use omnicaliber_core::execution::rule_executor::PreparedSvg;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Pair preserveAspectRatio with a viewBox on the same element except on images. Check the alignment and optional meet or slice mode.",
    );
    type Options = Options;
    type Prepared = PreparedSvg;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/svg-aspect-ratio"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A preserveAspectRatio value is invalid, or a same-element viewBox it requires is missing.",
                rationale: "A malformed aspect-ratio setting distorts or mis-fits the drawing in its viewport.",
                fix: "Use a valid preserveAspectRatio value and supply the viewBox it requires.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Svg,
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
        Ok(crate::evaluation::adapters::svg_aspect_ratio())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
