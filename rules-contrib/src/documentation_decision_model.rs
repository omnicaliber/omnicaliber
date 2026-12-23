//! Definition and configuration for `omnicaliber/documentation-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncMarkdown;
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
        "Match the declared page purpose, include required content and use imperative verbs for instructions. State uncertainty explicitly.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncMarkdown;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/documentation-decision-model",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Opt-in judgments of page purpose, required content, instruction voice, vocabulary usage, and uncertainty language.",
                rationale: "Missing dictionaries, uncertain judgments, and provider failures remain incomplete checks.",
                fix: "Review retained source evidence and uncalibrated scores. Supply missing context or correct the prose.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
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
        Ok(PreparedAsyncMarkdown(Arc::new(
            move |document, services, _, suppressions| {
                let policy = policy.clone();
                Box::pin(async move {
                    crate::evaluation::documentation::lint_semantic(
                        document,
                        &policy,
                        services.provider,
                        suppressions,
                    )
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
    documentation: crate::evaluation::documentation::DocumentationPolicy,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { documentation })
}
