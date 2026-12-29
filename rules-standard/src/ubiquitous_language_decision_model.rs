//! Definition and configuration for `omnicaliber/ubiquitous-language-decision-model`.
use crate::evaluation::language::Glossary;
use omnicaliber_core::execution::rule_executor::PreparedAsyncProse;
use omnicaliber_core::execution::{reference_view::Binding, rule_executor::Executor};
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
                    "The model scores the decoded sentence. A separate source excerpt can include code the model never saw. The highlight marks its first source fragment. The model does not identify the exact word.",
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
            semantics: "4".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options
            .language
            .validate()
            .map_err(|error| format!("language: {error}"))
    }
    fn metadata_for(options: &Self::Options) -> Metadata {
        let mut metadata = Self::metadata();
        if matches!(options.language.glossary, Glossary::Reference(_)) {
            metadata.locality = omnicaliber_core::rules::Locality::Project;
            metadata.available_in_browser = false;
        }
        metadata
    }

    fn reference(options: &Self::Options) -> Option<Binding> {
        let Glossary::Reference(reference) = &options.language.glossary else {
            return None;
        };
        let language = options.language.clone();
        Some(Binding {
            reference: reference.clone(),
            capability: "omnicaliber/glossary@1",
            apply: Arc::new(move |result| {
                Executor::AsyncProse(evaluator(language.clone(), result).0)
            }),
        })
    }

    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let text = match &options.language.glossary {
            Glossary::Inline(text) => Ok(text.clone()),
            Glossary::Reference(_) => Err("glossary reference requires a project run".into()),
        };
        Ok(evaluator(options.language, text))
    }
}

fn evaluator(
    policy: crate::evaluation::language::LanguagePolicy,
    text: Result<Arc<str>, String>,
) -> PreparedAsyncProse {
    let policy = Arc::new((policy, text));
    PreparedAsyncProse(Arc::new(move |document, provider, suppressions| {
        let policy = policy.clone();
        Box::pin(async move {
            let (policy, text) = policy.as_ref();
            match text {
                Ok(glossary) => {
                    crate::evaluation::language::lint(
                        document,
                        policy,
                        glossary,
                        provider,
                        suppressions,
                    )
                    .await
                }
                Err(error) => {
                    let mut result = omnicaliber_core::rules::CheckResult::default();
                    result.errors.push(format!("glossary: {error}").into());
                    result
                }
            }
        })
    }))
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
