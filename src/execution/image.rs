//! Capture OCR and visual checks against the original image snapshot.
use crate::{
    decisions::{DecisionOutcome, OpenRouter},
    execution::{rule_executor::Executor, run_results::RunReport},
    finding_management::suppressions::Suppressions,
    ocr::OcrBackend,
    rules::Rule,
    semantic::lint_prose_async_with,
    visual::Image,
};

/// Evaluate OCR and pixel stages without losing independent findings or failures.
/// Without `ocr`, text rules fail and pixel rules still run.
#[allow(
    clippy::too_many_lines,
    reason = "Keep independent OCR and pixel failures beside their shared completion accounting."
)]
pub async fn lint_image(
    bytes: Vec<u8>,
    rules: &[Rule],
    ocr: Option<(&dyn OcrBackend, &str)>,
    provider: Option<&OpenRouter>,
) -> RunReport {
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let granted = super::Granted::new(super::Services::new(provider));
    let planned = provider.is_some_and(OpenRouter::planning);
    let snapshot = crate::artifacts::evidence::Snapshot::new(&bytes);
    let mut selected = crate::rules::rule_ids(rules);
    selected.sort_unstable();
    selected.dedup();
    let mut artifact = super::capture::begin_snapshot(&selected, snapshot.clone())
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(crate::execution::identity::run_identities(rules, provider));
    if let Err(error) = super::applicability::Runner::asynchronous(crate::formats::InputKind::Image)
        .validate(rules, true)
    {
        super::capture::errors(&mut artifact, [error.to_string().into()]);
        return RunReport::new(vec![artifact.finish()], planned);
    }
    let mut runnable = Vec::new();
    for rule in super::rule_executor::distinct(rules) {
        if rule
            .metadata()
            .needs(crate::rule_services::RuleService::DecisionModel)
            && provider.is_none()
        {
            let mut error: super::ExecutionError =
                format!("{} requires a decision-model provider", rule.id()).into();
            error.local = Some(super::LocalFailureContext {
                artifact: snapshot.clone(),
                stage: super::AnalysisStage::Configuration,
                rule_ids: vec![rule.id().to_owned()],
            });
            super::capture::errors(&mut artifact, [error]);
        } else {
            runnable.push(rule);
        }
    }
    let text_rules: Vec<_> = runnable
        .iter()
        .copied()
        .filter(|rule| {
            matches!(
                rule.executor(),
                Executor::Prose(_) | Executor::AsyncProse(_)
            )
        })
        .cloned()
        .collect();
    if !text_rules.is_empty() {
        recognized_prose(&bytes, &text_rules, ocr, provider, &snapshot, &mut artifact).await;
    }
    let pixel_rules: Vec<_> = runnable
        .iter()
        .copied()
        .filter(|rule| matches!(rule.executor(), Executor::ImagePixels(_)))
        .collect();
    if !pixel_rules.is_empty() {
        match Image::from_png(bytes) {
            Ok(image) => {
                for rule in pixel_rules {
                    let Executor::ImagePixels(check) = rule.executor() else {
                        continue;
                    };
                    match check(&image, granted.to(rule).provider).await {
                        Ok(DecisionOutcome::Planned) => {}
                        Ok(DecisionOutcome::Evaluated(findings)) => artifact.record(
                            rule.rule_id(),
                            findings.iter().map(|finding| {
                                if finding.rule_id.as_str() == rule.id() {
                                    super::capture::visual(finding)
                                } else {
                                    Err(format!(
                                        "{}: evaluator emitted a finding for another rule: {}",
                                        rule.id(),
                                        finding.rule_id
                                    ))
                                }
                            }),
                        ),
                        Err(mut error) => {
                            if error.context.is_none() && error.local.is_none() {
                                error.local = Some(super::LocalFailureContext {
                                    artifact: snapshot.clone(),
                                    stage: super::AnalysisStage::Evaluation,
                                    rule_ids: vec![rule.id().to_owned()],
                                });
                            }
                            super::capture::errors(&mut artifact, [error]);
                        }
                    }
                }
            }
            Err(message) => {
                let mut error: super::ExecutionError = message.into();
                error.local = Some(super::LocalFailureContext {
                    artifact: snapshot,
                    stage: super::AnalysisStage::Parsing,
                    rule_ids: pixel_rules
                        .iter()
                        .map(|rule| rule.id().to_owned())
                        .collect(),
                });
                super::capture::errors(&mut artifact, [error]);
            }
        }
    }
    // Recognized image text has no comments, so it can hold no suppression to
    // report unused even when a text rule failed.
    for rule in rules
        .iter()
        .filter(|rule| matches!(rule.executor(), Executor::SuppressionFinalizer(_)))
    {
        artifact.mark_returned(rule.rule_id());
    }
    if planned {
        artifact.clear_completion();
    }
    RunReport::new(vec![artifact.finish()], planned)
}

/// Recognize `bytes` and run `text_rules` over the transcript, capturing into
/// `artifact`. An OCR failure fails only `text_rules`.
pub(super) async fn recognized_prose(
    bytes: &[u8],
    text_rules: &[Rule],
    ocr: Option<(&dyn OcrBackend, &str)>,
    provider: Option<&OpenRouter>,
    snapshot: &crate::artifacts::evidence::Snapshot,
    artifact: &mut crate::execution::run_results::ArtifactAccumulator,
) {
    match ocr
        .ok_or_else(|| "image text needs an OCR backend".to_owned())
        .and_then(|(backend, language)| backend.recognize(bytes, language))
        .and_then(|document| document.bind_input(bytes))
    {
        Ok(document) => {
            let suppressions = Suppressions::new(&document);
            lint_prose_async_with(
                &document,
                text_rules,
                provider,
                &suppressions,
                &mut super::capture::CheckSink::new(&document, artifact),
            )
            .await;
            for rule in text_rules {
                artifact.mark_returned(rule.rule_id());
            }
        }
        Err(error) => {
            let mut error: super::ExecutionError = error.into();
            error.local = Some(super::LocalFailureContext {
                artifact: snapshot.clone(),
                stage: super::AnalysisStage::Evaluation,
                rule_ids: text_rules.iter().map(|rule| rule.id().to_owned()).collect(),
            });
            super::capture::errors(artifact, [error]);
        }
    }
}
