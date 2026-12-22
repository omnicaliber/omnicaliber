//! Definition and configuration for `omnicaliber/html-description-length`.
use omnicaliber_core::execution::rule_executor::PreparedHtml;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub max_chars: usize,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Use at most {number:max_chars} meta description characters.");
    type Options = Options;
    type Prepared = PreparedHtml;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/html-description-length",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "The meta description is longer than the configured max_chars.",
                rationale: "An overlong description is truncated in search snippets and share cards.",
                fix: "Shorten the description below the configured limit.",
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
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::html(
            crate::evaluation::html::HtmlRule::DescriptionLength(
                crate::evaluation::text::CharacterLimit::new(
                    options.max_chars,
                    crate::evaluation::text::Whitespace::CollapseHtml,
                ),
            ),
        ))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(max_chars: usize) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { max_chars })
}
