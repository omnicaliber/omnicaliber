//! Definition and configuration for `omnicaliber/unused-suppression`.
use crate::execution::rule_executor::{self, PreparedSuppressionFinalizer};
use crate::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
crate::rule_definition!(Definition);
impl RuleDefinition for Definition {
    type Options = Options;
    type Prepared = PreparedSuppressionFinalizer;
    fn metadata() -> Metadata {
        Metadata {
            id: crate::rule_id::RuleId::from_static("omnicaliber/unused-suppression"),
            docs: crate::rules::catalog::RuleDoc {
                summary: "An omnicaliber-disable directive (or a rule it names) suppressed no finding on this run.",
                rationale: "A suppression that protects nothing is drift: the finding it was written for is gone, so the directive only hides future ones and misleads the next reader.",
                fix: "Remove the dead directive, or the dead rule id from it; --fix deletes a wholly dead directive.",
            },
            analysis: crate::rules::catalog::Analysis::Prose,
            requires_provider: false,
            needs_decision_model: false,
            requires_web_grounding: false,
            fix_safety: Some(crate::execution::fix::FixSafety::Safe),
            severity: crate::severity::Severity::Error,
            locality: crate::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(rule_executor::finalizer())
    }
}
