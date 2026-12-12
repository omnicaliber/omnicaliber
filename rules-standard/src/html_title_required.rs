//! Definition and configuration for `omnicaliber/html-title-required`.
use omnicaliber_core::execution::rule_executor::PreparedHtml;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    type Options = Options;
    type Prepared = PreparedHtml;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/html-title-required"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "The HTML head has no title, or the title text is whitespace only.",
                rationale: "The title is the page's primary label in browser tabs, bookmarks, and search results.",
                fix: "Add a nonblank title element as a direct child of the head.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Html,
            requires_provider: false,
            needs_decision_model: false,
            requires_web_grounding: false,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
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
        Ok(crate::evaluation::adapters::html(
            crate::evaluation::html::HtmlRule::TitleRequired,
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
