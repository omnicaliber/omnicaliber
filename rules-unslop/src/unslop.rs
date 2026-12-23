//! Definition and configuration for `omnicaliber/unslop-decision-model`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncProse;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Name the actor and action. Replace vague claims with specific evidence and break up long strings of nouns.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/unslop-decision-model"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model judges each sentence against the unslop checks, flagging AI-writing patterns such as stacked nouns and hollow phrasing.",
                rationale: "These patterns leave prose vague and padded; catching them tightens writing in ways a deterministic rule cannot judge.",
                fix: "Rewrite the flagged sentence. Each sub-check has its own stable ID to target.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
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
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedAsyncProse(std::sync::Arc::new(
            |document, provider, suppressions| {
                Box::pin(async move {
                    match provider {
                        Some(provider) => unslop(document, provider, suppressions).await,
                        None => omnicaliber_core::rules::CheckResult {
                            errors: vec![
                                "omnicaliber/unslop-decision-model requires a decision-model provider".into(),
                            ],
                            ..Default::default()
                        },
                    }
                })
            },
        )))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}

use futures_util::{StreamExt, stream};
use omnicaliber_core::{
    artifacts::markdown::FrequencyPolicy,
    artifacts::text::ProseArtifact,
    decisions::{DecisionOutcome, NoulQuestion, OpenRouter},
    execution::Finding,
    finding_management::suppressions::Suppressions,
};
struct Detector {
    id: &'static str,
    instructions: &'static str,
    threshold: f64,
    maximum: f64,
}
const DETECTORS: &[Detector] = &[
    Detector {
        id: "reduced_object_relative",
        instructions: "Does the sentence drop the relativizer 'that'/'which' from an object relative clause (e.g. 'the config the loader reads' instead of 'the config that the loader reads'), forcing the reader to backtrack?",
        threshold: 0.82,
        maximum: 2.0,
    },
    Detector {
        id: "long_dependency",
        instructions: "Are two words that belong together (a subject and its verb, a verb and its object) held apart by a long interrupting span, so the reader must keep the first word open across the whole middle?",
        threshold: 0.82,
        maximum: 2.0,
    },
    Detector {
        id: "low_frequency_phrasing",
        instructions: "Does the sentence contain a coined compound or word sequence nobody actually says (e.g. 'reader-patience budget', 'attention tax'), which looks precise but the reader has never met and must decode?",
        threshold: 0.82,
        maximum: 2.0,
    },
    Detector {
        id: "inanimate_subject_animate_verb",
        instructions: "Does an abstraction or inanimate thing take a human action (e.g. 'the asymmetry bites', 'the design invites misuse', 'latency punishes you'), so the reader reruns the parse when the subject cannot actually act?",
        threshold: 0.8,
        maximum: 2.0,
    },
    Detector {
        id: "nouns_verbed",
        instructions: "Is a noun used as a verb on the fly (e.g. 'calendar it', 'we'll inbox the replies', 'architect the solution'), forcing the reader to re-categorize the word mid-sentence?",
        threshold: 0.82,
        maximum: 2.0,
    },
    Detector {
        id: "stacked_nouns",
        instructions: "Are three or more nouns stacked in a row (e.g. 'customer data retention policy review'), so the reader cannot tell which noun modifies which until the last one lands?",
        threshold: 0.82,
        maximum: 2.0,
    },
    Detector {
        id: "puffery",
        instructions: "Does the sentence use empty praise or grandiosity instead of stating what happened (e.g. 'pivotal moment', 'testament to', 'evolving landscape', 'left an indelible mark')?",
        threshold: 0.75,
        maximum: 1.5,
    },
    Detector {
        id: "false_revelation",
        instructions: "Does the sentence dress an ordinary point as a profound insight (e.g. 'the real question is', 'at its core', 'fundamentally', 'X is the Y of Z'), without adding substance?",
        threshold: 0.75,
        maximum: 1.5,
    },
    Detector {
        id: "name_gesturing",
        instructions: "Does the sentence refer to something by a generic category noun or a 'that/which/who' description (e.g. 'a group', 'a new tool', 'the toolkit developers build on', 'the maker of X') where a specific proper name almost certainly exists and should be used instead?",
        threshold: 0.8,
        maximum: 2.0,
    },
    Detector {
        id: "goal_as_object",
        instructions: "Is the object of an announcement verb (proposed, shipped, launched, added, released, announced, introduced) a benefit or outcome rather than the concrete thing done (e.g. 'proposed making browser automation safe', 'launched to help creators monetize'), stating the aim instead of the act?",
        threshold: 0.8,
        maximum: 2.0,
    },
];

pub(crate) async fn unslop(
    document: &(impl ProseArtifact + ?Sized),
    provider: &OpenRouter,
    suppressions: &Suppressions,
) -> omnicaliber_core::rules::CheckResult {
    let mut result = omnicaliber_core::rules::CheckResult::default();
    let questions = DETECTORS
        .iter()
        .map(|detector| {
            (
                detector.id.to_owned(),
                NoulQuestion::new(detector.instructions),
            )
        })
        .collect();
    let prose = document.prose();
    let mut offset = 0;
    // A deliberately simple splitter. Source locations always come from the prose map.
    let mut sentences = Vec::new();
    for chunk in prose.text().split_inclusive(['.', '!', '?']) {
        let start = offset + chunk.len() - chunk.trim_start().len();
        offset += chunk.len();
        let end = offset - (chunk.len() - chunk.trim_end().len());
        if start >= end {
            continue;
        }
        match prose.occurrence(start..end) {
            Ok(occurrence)
                if !suppressions.suppressed(
                    document,
                    "omnicaliber/unslop-decision-model",
                    occurrence.spans[0].start,
                ) =>
            {
                sentences.push(start..end);
            }
            Ok(_) => {}
            Err(error) => result.errors.push(error.to_string().into()),
        }
    }
    let mut pending = stream::iter(sentences.into_iter().map(|span| {
        let questions = &questions;
        let prose = &prose;
        async move {
            let result = provider
                .decide_with_context(
                    &provider.request_context("omnicaliber/unslop-decision-model"),
                    serde_json::json!({"sentence": &prose.text()[span.clone()]}),
                    questions,
                )
                .await;
            (span, result)
        }
    }))
    .buffer_unordered(16);
    let mut hits = vec![Vec::new(); DETECTORS.len()];
    while let Some((span, outcome)) = pending.next().await {
        match outcome {
            Ok(DecisionOutcome::Planned) => {}
            Ok(DecisionOutcome::Evaluated(answers)) => {
                for (index, detector) in DETECTORS.iter().enumerate() {
                    if answers[detector.id] >= detector.threshold {
                        hits[index].push(span.clone());
                    }
                }
            }
            Err(error) => result.errors.push(error),
        }
    }
    for (detector, mut spans) in DETECTORS.iter().zip(hits) {
        spans.sort_by_key(|span| span.start);
        let frequency = FrequencyPolicy::new(1000.0, detector.maximum)
            .and_then(|policy| prose.frequency(spans, policy));
        match frequency {
            Ok(frequency) if frequency.exceeded => {
                result.findings.push(detector.finding(frequency));
            }
            Err(error) => result.errors.push(error.to_string().into()),
            _ => {}
        }
    }
    result
}

impl Detector {
    fn finding(&self, result: omnicaliber_core::artifacts::markdown::FrequencyResult) -> Finding {
        Finding {
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/unslop-decision-model",
            ),
            finding_code: Some(self.id.into()),
            reference_type: None,
            structured: None,
            message: format!(
                "{}: {} sentences above probability {}, {:.2} per 1000 words exceeds {}.",
                self.id,
                result.occurrences.len(),
                self.threshold,
                result.rate,
                self.maximum
            ),
            span: result.occurrences[0].spans[0].clone(),
            related: Vec::new(),
            frequency: Some(result),
            // Aggregate rate finding: per-sentence model thresholds are already
            // applied in `DETECTORS`, so there is no single probability here.
            confidence: None,
            fix: None,
        }
    }
}
