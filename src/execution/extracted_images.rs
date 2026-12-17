//! Evaluate document image candidates without losing their parent provenance.
//!
//! Pixel rules read each extracted image directly. Prose rules read its OCR
//! transcript, so their findings chain two hops: word boxes in the image, and
//! the image's location in the parent document.
use crate::{
    classify::{self, ArtifactSignals, Modality},
    config::FacetPlan,
    decisions::{DecisionOutcome, OpenRouter},
    execution::rule_executor::Executor,
    execution::run_results::{Failure, RunReport},
    facet::Facets,
    image_extraction::Extraction,
    ocr::OcrBackend,
    rules::Rule,
    visual::Image,
};

/// Evaluate extracted occurrences while retaining parent provenance and coverage.
/// Pixel rules read each image; prose rules read its OCR transcript through
/// `ocr`, and their findings record its derivation. A failure on one image
/// fails only the rules it belongs to.
#[allow(
    clippy::too_many_lines,
    reason = "Keep candidate provenance, facet gating, and partial failure accounting in one traversal."
)]
pub async fn lint_extracted_images(
    mut extraction: Extraction,
    rules: &[Rule],
    ocr: Option<ImageOcr<'_>>,
    plan: Option<&FacetPlan>,
    provider: Option<&OpenRouter>,
) -> RunReport {
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let granted = super::Granted::new(super::Services::new(provider));
    let planned = provider.is_some_and(OpenRouter::planning);
    let mut selected = crate::rules::rule_ids(rules);
    selected.sort_unstable();
    selected.dedup();
    let mut artifact = super::capture::begin_snapshot(&selected, extraction.parent.clone())
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(super::identity::run_identities(rules, provider));
    super::capture::errors(
        &mut artifact,
        std::mem::take(&mut extraction.errors)
            .into_iter()
            .map(Into::into),
    );
    let mut images = Vec::new();
    let supported = rules.iter().all(|rule| {
        matches!(
            rule.executor(),
            Executor::ImagePixels(_) | Executor::SuppressionFinalizer(_)
        ) || prose(rule)
    });
    if supported {
        for rule in rules {
            artifact
                .empty_targets
                .insert(rule.rule_id().clone(), "no eligible extracted images");
        }
        for candidate in &extraction.images {
            let image = match Image::from_png(candidate.png.clone()) {
                Ok(image) => image,
                Err(error) => {
                    super::capture::errors(
                        &mut artifact,
                        [format!("{}: {error}", candidate.location).into()],
                    );
                    continue;
                }
            };
            let (facets, errors) = if let Some(plan) = plan {
                classify::classify(
                    plan,
                    &ArtifactSignals::default(),
                    &Modality::image(&candidate.png),
                    provider,
                )
                .await
            } else {
                (Facets::new(), Vec::new())
            };
            // Classification decides only facet-gated rules, so its errors
            // fail those rules and leave the others to run.
            let gated: Vec<String> = plan
                .map(|plan| {
                    rules
                        .iter()
                        .filter(|rule| plan.requires().contains_key(rule.id()))
                        .map(|rule| rule.id().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            super::capture::errors(
                &mut artifact,
                errors.into_iter().map(|error| {
                    let mut error: super::ExecutionError =
                        format!("{}: {error}", candidate.location).into();
                    if !gated.is_empty() {
                        error.local = Some(super::LocalFailureContext {
                            artifact: extraction.parent.clone(),
                            stage: super::AnalysisStage::Evaluation,
                            rule_ids: gated.clone(),
                        });
                    }
                    error
                }),
            );
            let applicable = if let Some(plan) = plan.filter(|_| !planned) {
                classify::gate(rules.to_vec(), plan, &facets, |rule| rule.id())
            } else {
                rules.to_vec()
            };
            images.push(serde_json::json!({"location": candidate.location, "facets": facets, "skipped": applicable.is_empty()}));
            if applicable.is_empty() {
                continue;
            }
            for rule in &applicable {
                artifact.empty_targets.remove(rule.rule_id());
            }
            let text: Vec<_> = applicable
                .iter()
                .filter(|rule| prose(rule))
                .cloned()
                .collect();
            if !text.is_empty() {
                recognize(
                    &mut artifact,
                    candidate,
                    &text,
                    ocr,
                    provider,
                    &extraction,
                    &facets,
                )
                .await;
            }
            for rule in super::rule_executor::distinct(&applicable) {
                let Executor::ImagePixels(check) = rule.executor() else {
                    continue;
                };
                match check(&image, granted.to(rule).provider).await {
                    Ok(DecisionOutcome::Planned) => {}
                    Err(error) => {
                        let mut error: super::ExecutionError =
                            format!("{}: {error}", candidate.location).into();
                        error.local = Some(super::LocalFailureContext {
                            artifact: extraction.parent.clone(),
                            stage: super::AnalysisStage::Evaluation,
                            rule_ids: vec![rule.id().to_owned()],
                        });
                        super::capture::errors(&mut artifact, [error]);
                    }
                    Ok(DecisionOutcome::Evaluated(findings)) => {
                        for finding in findings {
                            if finding.rule_id.as_str() != rule.id() {
                                artifact.fail(Failure::rule(
                                    rule.rule_id().clone(),
                                    format!(
                                        "evaluator emitted a finding for another rule: {}",
                                        finding.rule_id
                                    ),
                                ));
                                continue;
                            }
                            match capture_finding(
                                &finding,
                                &extraction.parent,
                                &candidate.location,
                                &extraction.method,
                                extraction.coverage,
                                &facets,
                            ) {
                                Ok(finding) => artifact.push_finding(rule.rule_id(), finding),
                                Err(message) => {
                                    artifact.fail(Failure::rule(rule.rule_id().clone(), message));
                                }
                            }
                        }
                    }
                }
            }
        }
        if !planned {
            for id in artifact.selected().to_vec() {
                artifact.mark_returned(&id);
            }
        }
    } else {
        super::capture::errors(
            &mut artifact,
            ["extracted images require pixel or prose evaluation stages".into()],
        );
    }
    let mut report = RunReport::new(vec![artifact.finish()], planned);
    report.set_details(serde_json::json!({
        "parent": extraction.parent, "method": extraction.method, "coverage": extraction.coverage, "images": images,
    }));
    report
}

/// OCR for prose rules over extracted images, and the derivation it records.
#[derive(Clone, Copy)]
pub struct ImageOcr<'a> {
    /// Recognition engine.
    pub backend: &'a dyn OcrBackend,
    /// Recognition language.
    pub language: &'a str,
    /// Derivation name recorded on findings, such as `image-ocr`.
    pub derivation: &'static str,
}

fn prose(rule: &Rule) -> bool {
    matches!(
        rule.executor(),
        Executor::Prose(_) | Executor::AsyncProse(_)
    )
}

/// OCR one candidate and run `text` over its transcript in a scratch artifact
/// bound to the image, then move its findings and failures to the parent with
/// the candidate's location.
async fn recognize(
    artifact: &mut super::run_results::ArtifactAccumulator,
    candidate: &crate::image_extraction::Candidate,
    text: &[Rule],
    ocr: Option<ImageOcr<'_>>,
    provider: Option<&OpenRouter>,
    extraction: &Extraction,
    facets: &Facets,
) {
    let location = &candidate.location;
    // As in `lint_image`, a model-backed rule without a provider fails before
    // recognition rather than relying on the rule to report it.
    let (text, unprovided): (Vec<Rule>, Vec<Rule>) = text.iter().cloned().partition(|rule| {
        provider.is_some()
            || !rule
                .metadata()
                .needs(crate::rule_services::RuleService::DecisionModel)
    });
    for rule in &unprovided {
        artifact.fail(Failure::rule(
            rule.rule_id().clone(),
            format!(
                "{location}: {} requires a decision-model provider",
                rule.id()
            ),
        ));
    }
    if text.is_empty() {
        return;
    }
    let text = text.as_slice();
    let snapshot = crate::artifacts::evidence::Snapshot::new(&candidate.png);
    let mut selected = crate::rules::rule_ids(text);
    selected.sort_unstable();
    selected.dedup();
    let mut scratch = super::capture::begin_snapshot(&selected, snapshot.clone())
        .with_finding_policy(crate::execution::capture::rule_policy(text))
        .with_identities(super::identity::run_identities(text, provider));
    super::image::recognized_prose(
        &candidate.png,
        text,
        ocr.map(|ocr| (ocr.backend, ocr.language)),
        provider,
        &snapshot,
        &mut scratch,
    )
    .await;
    let derivation = ocr.map_or("image-ocr", |ocr| ocr.derivation);
    let scratch = scratch.finish();
    for finding in scratch.findings() {
        let mut finding = finding.clone();
        finding.derivations = vec![derivation.to_owned()];
        let id = finding.rule_id.clone();
        artifact.push_finding(
            &id,
            with_parent(
                finding,
                &extraction.parent,
                &candidate.location,
                &extraction.method,
                extraction.coverage,
                facets,
            ),
        );
    }
    for failure in scratch.failures() {
        artifact.fail(Failure {
            message: format!("{}: {}", candidate.location, failure.message),
            location: None,
            related: Vec::new(),
            ..failure.clone()
        });
    }
    artifact.extend_execution_errors(scratch.execution_errors().iter().cloned().map(
        |mut error| {
            error.message = format!("{location}: {}", error.message);
            error.stopped = None;
            error
        },
    ));
    artifact.extend_claim_analyses(scratch.claim_analyses().iter().cloned());
}

fn capture_finding(
    finding: &crate::visual::VisualFinding,
    parent: &crate::artifacts::evidence::Snapshot,
    location: &crate::image_extraction::Location,
    method: &str,
    coverage: crate::image_extraction::Coverage,
    facets: &Facets,
) -> Result<super::run_results::Diagnostic, String> {
    Ok(with_parent(
        super::capture::visual(finding)?,
        parent,
        location,
        method,
        coverage,
        facets,
    ))
}

/// Tie a finding over an extracted image to its place in the parent document.
fn with_parent(
    mut finding: super::run_results::Diagnostic,
    parent: &crate::artifacts::evidence::Snapshot,
    location: &crate::image_extraction::Location,
    method: &str,
    coverage: crate::image_extraction::Coverage,
    facets: &Facets,
) -> super::run_results::Diagnostic {
    finding.origin = Some(serde_json::json!({
        "parent": parent, "location": location, "method": method,
        "coverage": coverage, "image": finding.primary().evidence.representation().original(),
        "facets": facets,
    }));
    finding.message = format!("{location}: {}", finding.message);
    finding.related.push(super::RelatedLocation::CrossArtifact {
        artifact: crate::artifacts::evidence::ArtifactRef {
            project: "extracted-image-parent".into(),
            path: "<input>".into(),
            revision: parent.digest().into(),
        },
        anchor: None,
    });
    finding
}
