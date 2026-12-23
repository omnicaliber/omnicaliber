//! Definition and configuration for `omnicaliber/svg-visual-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncSvg;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Render the SVG at its intended size and leave enough space for every label inside the viewport.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncSvg;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/svg-visual-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model reviews the rendered SVG and reports overlapping or clipped text.",
                rationale: "Overlapping or cut-off labels are legibility defects that markup-only checks cannot see.",
                fix: "Adjust layout, sizing, or the viewport so text is neither overlapped nor clipped. This is an experimental review threshold.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::SvgPixels,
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
        Ok(crate::evaluation::visual::svg_visual())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
