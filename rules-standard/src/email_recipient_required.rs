//! Definition and configuration for `omnicaliber/email-recipient-required`.
use omnicaliber_core::execution::rule_executor::PreparedEmail;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    type Options = Options;
    type Prepared = PreparedEmail;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/email-recipient-required",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "No valid mailbox appears in the To, Cc, or Bcc headers.",
                rationale: "A message whose header carries no recipient has nowhere to go unless the SMTP envelope supplies one.",
                fix: "Add at least one valid recipient, or disable this rule when recipients come only from the envelope.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Email,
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
        Ok(crate::evaluation::adapters::email(
            crate::evaluation::email::EmailRule::RecipientRequired,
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
