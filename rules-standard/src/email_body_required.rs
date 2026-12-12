//! Definition and configuration for `omnicaliber/email-body-required`.
use omnicaliber_core::execution::rule_executor::PreparedEmail;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    type Options = Options;
    type Prepared = PreparedEmail;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/email-body-required"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "The message has no visible plain text, HTML prose, or image content.",
                rationale: "An empty body reads as a mistake or a broken template to the recipient.",
                fix: "Add inline text, HTML prose, or an image to the body. This is a static content check, not a rendered-visibility guarantee.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Email,
            requires_provider: false,
            needs_decision_model: false,
            requires_web_grounding: false,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::email(
            crate::evaluation::email::EmailRule::BodyRequired,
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
