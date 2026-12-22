//! Definition and configuration for `omnicaliber/html-img-alt`.
use omnicaliber_core::execution::rule_executor::PreparedHtml;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Describe the purpose of each image in its alt attribute. Use an empty alt attribute for decorative images.",
    );
    type Options = Options;
    type Prepared = PreparedHtml;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/html-img-alt"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "An HTML image has no alt attribute. Empty alt passes.",
                rationale: "Alt text is the accessible and fallback representation of an image.",
                fix: "Add an alt attribute; use empty alt for a decorative image.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Html,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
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
        Ok(crate::evaluation::adapters::html(
            crate::evaluation::html::HtmlRule::ImageAlt,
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
