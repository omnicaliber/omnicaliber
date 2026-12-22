//! Definition and configuration for `omnicaliber/prose-placeholder`.
use omnicaliber_core::execution::rule_executor::PreparedProse;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some("Replace unresolved placeholders in prose.");
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/prose-placeholder"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "An unresolved placeholder token (a {{mustache}}, *|merge|*, or %percent% tag) remains in prose.",
                rationale: "A placeholder left in finished prose means a personalization or templating step was skipped, so the reader sees a raw token. Gating it on the email genre (ADR 0026) keeps it off documents where braces are legitimate syntax.",
                fix: "Render or remove the placeholder, or target this rule only at the conceptual types where templating applies.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::placeholder::placeholder())
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
