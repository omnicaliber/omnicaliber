//! Definition and configuration for `omnicaliber/ubiquitous-language-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncProse;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use std::sync::Arc;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub language: crate::evaluation::language::LanguagePolicy,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Use each glossary term in its defined sense. Distinguish related concepts consistently throughout the document.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/ubiquitous-language-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model judges prose against a configured glossary and flags misused project terminology.",
                rationale: "Inconsistent terminology confuses readers and erodes the shared vocabulary a project's docs depend on.",
                fix: "Use the glossary's preferred term, or update the glossary if the usage is intended.",
                limitations: &[
                    "A candidate filter can miss unexpected synonyms. A context limit can hide distant definitions.",
                    "The model scores the whole passage quoted in the finding. The highlight marks its first source fragment. The model does not identify the exact word.",
                    omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION,
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: true,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "2".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options
            .language
            .validate()
            .map_err(|error| format!("language: {error}"))
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let policy = options.language;
        Ok(PreparedAsyncProse(Arc::new(
            move |document, provider, suppressions| {
                let policy = policy.clone();
                Box::pin(async move {
                    crate::evaluation::language::lint(document, &policy, provider, suppressions)
                        .await
                })
            },
        )))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(
    language: crate::evaluation::language::LanguagePolicy,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { language })
}
