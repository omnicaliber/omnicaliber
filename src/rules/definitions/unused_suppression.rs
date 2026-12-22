//! Definition and configuration for `omnicaliber/unused-suppression`.
use crate::rule_definition::{Metadata, PreparedSuppressionFinalizer, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
crate::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some("Remove unused suppression directives.");
    type Options = Options;
    type Prepared = PreparedSuppressionFinalizer;
    fn metadata() -> Metadata {
        Metadata {
            id: crate::rule_id::RuleId::from_static("omnicaliber/unused-suppression"),
            docs: crate::rules::catalog::RuleDoc {
                summary: "An omnicaliber-disable directive (or a rule it names) suppressed no finding on this run.",
                rationale: "A suppression that protects nothing is drift: the finding it was written for is gone, so the directive only hides future ones and misleads the next reader.",
                fix: "Remove the dead directive, or the dead rule id from it; --fix deletes a wholly dead directive.",
                limitations: &[],
            },
            analysis: crate::rules::catalog::Analysis::Prose,
            services: crate::rule_services::RuleServices::NONE,
            fix_safety: Some(crate::execution::fix::FixSafety::Safe),
            severity: crate::severity::Severity::Error,
            locality: crate::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: true,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedSuppressionFinalizer)
    }
}
