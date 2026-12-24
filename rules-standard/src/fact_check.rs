//! Definition and configuration for `omnicaliber/fact-check`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncProse;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use std::sync::Arc;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    #[serde(default)]
    pub fact_check: crate::evaluation::fact_check::FactCheckPolicy,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Verify names, numbers and dates against public sources. Distinguish public claims from internal information.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/fact-check"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Extracts verifiable claims, withholds any that reference internal information, and reports a verdict (supported, contradicted, insufficient, or ambiguous) for each remaining claim, checked against the model's training data (Jev) or live web evidence with citations (Parallel).",
                rationale: "A document can state confident facts that are wrong or unverifiable; checking them catches errors a style or schema rule never could, while the local egress gate keeps internal content off the external verifier.",
                fix: "Correct or remove a contradicted claim, or cite a source. Raise salience_floor to check fewer, higher-value claims; a withheld claim was judged internal and never sent.",
                limitations: &[
                    "Use `fact_check.salience_context` to tell the selection model which decisions readers make. For example, developers planning an upgrade need to know which defaults changed. The verifier receives only the claim.",
                    omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION,
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Info,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "2".into(),
        }
    }

    fn metadata_for(options: &Self::Options) -> Metadata {
        let mut metadata = Self::metadata();
        if options.fact_check.verifier == crate::evaluation::fact_check::Verifier::Parallel {
            metadata.services = metadata
                .services
                .with(omnicaliber_core::rule_services::RuleService::WebSearch);
            metadata.available_in_browser = false;
        }
        metadata
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options
            .fact_check
            .validate()
            .map_err(|error| format!("fact_check: {error}"))
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let policy = options.fact_check;
        Ok(PreparedAsyncProse(Arc::new(
            move |document, provider, suppressions| {
                let policy = policy.clone();
                Box::pin(async move {
                    let verifier = provider
                        .and_then(omnicaliber_core::decisions::OpenRouter::verifier)
                        .or(provider);
                    crate::evaluation::fact_check::lint(
                        document,
                        &policy,
                        provider,
                        verifier,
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
    fact_check: crate::evaluation::fact_check::FactCheckPolicy,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { fact_check })
}
