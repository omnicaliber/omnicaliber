//! Evaluate document image candidates without losing their parent provenance.
use crate::{
    classify::{self, ArtifactSignals, Modality},
    config::FacetPlan,
    decisions::{DecisionOutcome, OpenRouter},
    execution::rule_executor::Executor,
    execution::run_results::{Failure, RunReport},
    facet::Facets,
    image_extraction::Extraction,
    rules::Rule,
    visual::Image,
};

/// Evaluate extracted occurrences while retaining parent provenance and coverage.
#[allow(
    clippy::too_many_lines,
    reason = "Keep candidate provenance, facet gating, and partial failure accounting in one traversal."
)]
pub async fn lint_extracted_images(
    extraction: Extraction,
    rules: &[Rule],
    plan: Option<&FacetPlan>,
    provider: Option<&OpenRouter>,
) -> RunReport {
    let scoped = provider.map(OpenRouter::for_artifact);
    let provider = scoped.as_ref();
    let planned = provider.is_some_and(OpenRouter::planning);
    let mut selected = crate::rules::rule_ids(rules);
    selected.sort_unstable();
    selected.dedup();
    let mut artifact = super::capture::begin_snapshot(&selected, extraction.parent.clone())
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    super::capture::errors(&mut artifact, extraction.errors.into_iter().map(Into::into));
    let mut images = Vec::new();
    let supported = rules
        .iter()
        .all(|rule| matches!(rule.executor(), Executor::ImagePixels(_)));
    if supported {
        for candidate in extraction.images {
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
            super::capture::errors(
                &mut artifact,
                errors
                    .into_iter()
                    .map(|error| format!("{}: {error}", candidate.location).into()),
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
            let mut seen = std::collections::HashSet::new();
            for rule in &applicable {
                if !seen.insert(rule.id()) {
                    continue;
                }
                let Executor::ImagePixels(check) = rule.executor() else {
                    continue;
                };
                match check(&image, provider).await {
                    Ok(DecisionOutcome::Planned) => {}
                    Err(error) => super::capture::errors(
                        &mut artifact,
                        [format!("{}: {error}", candidate.location).into()],
                    ),
                    Ok(DecisionOutcome::Evaluated(findings)) => {
                        for finding in findings {
                            if finding.rule_id.as_str() != rule.id() {
                                artifact.fail(Failure {
                                    extension: rule.id().into(),
                                    message: format!(
                                        "evaluator emitted a finding for another rule: {}",
                                        finding.rule_id
                                    ),
                                });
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
                                Ok(finding) => artifact.push_finding(rule.id(), finding),
                                Err(message) => artifact.fail(Failure {
                                    extension: rule.id().to_owned(),
                                    message,
                                }),
                            }
                        }
                    }
                }
            }
        }
        if !planned {
            for id in &selected {
                artifact.mark_returned(id);
            }
        }
    } else {
        super::capture::errors(
            &mut artifact,
            ["extracted images require pixel evaluation stages".into()],
        );
    }
    let mut report = RunReport::new(vec![artifact.finish()], planned);
    report.set_details(serde_json::json!({
        "parent": extraction.parent, "method": extraction.method, "coverage": extraction.coverage, "images": images,
    }));
    report
}

fn capture_finding(
    finding: &crate::visual::VisualFinding,
    parent: &crate::artifacts::evidence::Snapshot,
    location: &crate::image_extraction::Location,
    method: &str,
    coverage: crate::image_extraction::Coverage,
    facets: &Facets,
) -> Result<super::run_results::Diagnostic, String> {
    let mut finding = super::capture::visual(finding)?;
    finding.origin = Some(serde_json::json!({
        "parent": parent, "location": location, "method": method,
        "coverage": coverage, "image": finding.fragments[0].evidence.representation().original(),
        "facets": facets,
    }));
    finding.message = format!("{location}: {}", finding.message);
    finding.related.push(super::RelatedLocation::CrossArtifact {
        artifact: crate::artifacts::evidence::Target {
            project: "extracted-image-parent".into(),
            path: "<input>".into(),
            revision: parent.digest().into(),
        },
        anchor: None,
    });
    Ok(finding)
}
