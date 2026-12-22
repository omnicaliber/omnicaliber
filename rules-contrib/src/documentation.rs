//! Definition and configuration for `omnicaliber/documentation`.
use omnicaliber_core::execution::rule_executor::PreparedMarkdown;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use std::sync::Arc;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub documentation: crate::evaluation::documentation::DocumentationPolicy,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Limit procedural sentences to 20 words and descriptive sentences to 25. Keep paragraphs to six sentences or fewer. Check the mode for each section.",
    );
    type Options = Options;
    type Prepared = PreparedMarkdown;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/documentation"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Check scoped Markdown sentence and paragraph limits, punctuation, vocabulary spelling, and structure under Issue 9.",
                rationale: "Declared deterministic checks cannot establish approved meanings or page purpose.",
                fix: "Correct the source or supply a narrowly justified exception. Review omitted checks before claiming conformance.",
                limitations: &[
                    "Doesn't check text inside HTML blocks, such as `<details>`, or an indented admonition body after a blank line, which is code in CommonMark.",
                    "In MDX, doesn't check component props, or JavaScript in imports, exports, and expressions.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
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

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options
            .documentation
            .validate()
            .map_err(|error| format!("documentation: {error}"))
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let policy = options.documentation;
        Ok(PreparedMarkdown(Arc::new(move |document, suppressions| {
            let mut result = match policy.check(document) {
                Ok(findings) => omnicaliber_core::rules::CheckResult {
                    findings,
                    ..Default::default()
                },
                Err(error) => omnicaliber_core::rules::CheckResult {
                    errors: vec![error.to_string().into()],
                    ..Default::default()
                },
            };
            result.findings.retain(|finding| {
                !suppressions.suppressed(document, "omnicaliber/documentation", finding.span.start)
            });
            result
        })))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(
    documentation: crate::evaluation::documentation::DocumentationPolicy,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { documentation })
}
