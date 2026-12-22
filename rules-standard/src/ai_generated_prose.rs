//! Definition and configuration for `omnicaliber/ai-generated-prose`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncProse;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Minimum number of non-whitespace Unicode characters to submit.
    #[serde(default = "minimum")]
    #[schemars(range(min = 1))]
    min_characters: usize,
    /// Count AI-assisted editing alongside AI generation.
    #[serde(default)]
    include_ai_assisted: bool,
}
const fn minimum() -> usize {
    300
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Review flagged passages with the author before publication.");
    type Options = Options;
    type Prepared = PreparedAsyncProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/ai-generated-prose"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Pangram scores passages of decoded prose for signs of AI generation.",
                rationale: "A publication policy may require a reviewer to check how contributors created the work.",
                fix: "Ask the contributor for source material. A detector score cannot establish authorship.",
                limitations: &[
                    "Requires the Pangram provider and a budget. Detection can misclassify human work.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: Some(0.95),
            supports_confidence_threshold: true,
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        if options.min_characters == 0 {
            return Err("min_characters must be positive".into());
        }
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Err("Pangram requires a native host".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedAsyncProse(std::sync::Arc::new(
            move |document, provider, suppressions| {
                let options = options.clone();
                Box::pin(async move {
                    let mut report = omnicaliber_core::rules::CheckResult::default();
                    if let Err(error) =
                        check(document, provider, suppressions, &options, &mut report).await
                    {
                        report.errors.push(error);
                    }
                    report
                })
            },
        )))
    }
}

#[cfg(not(target_arch = "wasm32"))]
const ID: &str = "omnicaliber/ai-generated-prose";

#[cfg(not(target_arch = "wasm32"))]
async fn check(
    document: &dyn omnicaliber_core::artifacts::text::ProseArtifact,
    provider: Option<&omnicaliber_core::decisions::OpenRouter>,
    suppressions: &omnicaliber_core::finding_management::suppressions::Suppressions,
    options: &Options,
    report: &mut omnicaliber_core::rules::CheckResult,
) -> Result<(), omnicaliber_core::execution::ExecutionError> {
    use omnicaliber_core::{
        artifacts::prose::UnreadRegion,
        decisions::{DecisionOutcome, DetectionInput},
        execution::Finding,
    };
    let prose = document.prose();
    let text = prose.text();
    if text.trim().is_empty() {
        return Ok(());
    }
    let first = prose
        .occurrence(0..text.len())
        .map_err(|e| e.to_string())?
        .spans[0]
        .clone();
    if suppressions.suppressed(document, ID, first.start) {
        return Ok(());
    }
    if text.chars().filter(|c| !c.is_whitespace()).count() < options.min_characters {
        report.unread.push(UnreadRegion {
            span: first,
            reason: format!(
                "{ID} skipped prose below {} non-whitespace characters",
                options.min_characters
            ),
        });
        return Ok(());
    }
    let provider = provider.ok_or("Pangram requires a provider")?;
    let DecisionOutcome::Evaluated(value) =
        provider.detect_ai(ID, DetectionInput::Prose(text)).await?
    else {
        return Ok(());
    };
    let version = value.version;
    report
        .errors
        .extend(value.errors.into_iter().map(Into::into));
    for passage in value.passages {
        report.evaluate("Pangram passage", |report| {
            let occurrence = prose.occurrence(passage.range)?;
            let span = occurrence.spans[0].clone();
            if suppressions.suppressed(document, ID, span.start) {
                return Ok(());
            }
            let (label, score) = score(passage.probabilities, options.include_ai_assisted);
            report.findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
                finding_code: Some("ai-generated-prose".into()),
                reference_type: None,
                structured: None,
                message: format!("Pangram {version} estimates {label} at {score:.3}. Review this passage with the author."),
                span,
                related: occurrence.spans.into_iter().skip(1).map(omnicaliber_core::execution::RelatedLocation::SameArtifact).collect(),
                frequency: None,
                confidence: Some(score),
                fix: None,
            });
            Ok(())
        });
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn score([_, assisted, generated]: [f64; 3], include_assisted: bool) -> (&'static str, f64) {
    if include_assisted {
        (
            "AI generation or assistance",
            (generated + assisted).min(1.0),
        )
    } else {
        ("AI generation", generated)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn scores_generation_separately_from_assistance() {
    let probabilities = [0.05, 0.90, 0.05];
    assert!((score(probabilities, false).1 - 0.05).abs() < f64::EPSILON);
    assert!(score(probabilities, true).1 >= 0.95);
}
