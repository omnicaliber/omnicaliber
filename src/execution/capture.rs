//! Convert source-backed findings once, before baseline policy or reporting.
use super::run_results::{Diagnostic, Fragment};
use crate::artifacts::{evidence, text::TextSource};
use crate::execution::{Finding, RelatedLocation};
use crate::severity::Severity;
use std::ops::Range;

struct Source<'a>(&'a str);
impl TextSource for Source<'_> {
    fn resolve_evidence(&self, span: Range<usize>) -> Result<evidence::Evidence, String> {
        evidence::source(self.0, span)
    }
    fn source(&self) -> &str {
        self.0
    }
}

/// Capture original evidence and its line-relative baseline context.
///
/// # Errors
/// Rejects invalid source spans and UTF-8 boundaries.
pub fn fragment(source: &str, span: Range<usize>) -> Result<Fragment, String> {
    let excerpt = source
        .get(span.clone())
        .ok_or("invalid source evidence span")?;
    let position = Source(source)
        .position(span.start)
        .ok_or("invalid source position")?;
    let start = source[..span.start]
        .rfind(['\r', '\n'])
        .map_or(0, |offset| offset + 1);
    let end = if span == (0..0) {
        source.len()
    } else {
        source[span.end..]
            .find(['\r', '\n'])
            .map_or(source.len(), |offset| span.end + offset)
    };
    Ok(Fragment {
        path: None,
        source: "primary".into(),
        evidence: evidence::source(source, span.clone())?,
        structured: None,
        excerpt: excerpt.into(),
        context: source[start..end].into(),
        context_occurrences: crate::artifacts::text::normalized_occurrences(
            source,
            &source[start..end],
        ),
        context_span: (span.start - start)..(span.end - start),
        span,
        line: position.line,
        column: position.column,
    })
}

/// Capture a built-in finding without discarding its supporting evidence.
///
/// # Errors
/// Rejects invalid original-source evidence.
pub fn diagnostic(
    source: &str,
    finding: &Finding,
    severity: Severity,
) -> Result<Diagnostic, String> {
    diagnostic_for(&Source(source), finding, severity)
}

/// Ground a check result against its adapter before the input is released.
/// # Errors
/// Rejects unsupported or invalid mappings without inventing source evidence.
pub fn diagnostic_for(
    document: &(impl TextSource + ?Sized),
    finding: &Finding,
    severity: Severity,
) -> Result<Diagnostic, String> {
    let source = document.source();
    let capture = |span: Range<usize>, coarse: bool| {
        let mut item = fragment(source, span.clone())?;
        item.evidence = document.resolve_evidence(span)?;
        if coarse {
            item.evidence.coarse();
        }
        Ok::<_, String>(item)
    };
    let mut supporting = finding
        .frequency
        .iter()
        .flat_map(|frequency| &frequency.occurrences)
        .flat_map(|item| item.spans.clone())
        .peekable();
    // The first occurrence can already serve as the primary anchor.
    let skip_primary = usize::from(supporting.peek() == Some(&finding.span));
    let spans = std::iter::once(finding.span.clone()).chain(supporting.skip(skip_primary));
    let mut fragments = spans
        .into_iter()
        .map(|span| {
            capture(
                span,
                finding
                    .structured
                    .as_ref()
                    .is_some_and(|address| address.coarse),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(primary) = fragments.first_mut() {
        primary.structured.clone_from(&finding.structured);
    }
    for related in &finding.related {
        match related {
            RelatedLocation::SameArtifact(span) => fragments.push(capture(span.clone(), false)?),
            RelatedLocation::Structured { span, address } => {
                let mut item = capture(span.clone(), address.coarse)?;
                item.structured = Some(address.clone());
                fragments.push(item);
            }
            _ => {}
        }
    }
    Ok(Diagnostic {
        producer: super::run_results::Producer::Builtin,
        rule_id: finding.rule_id.to_string(),
        check_id: finding.check_id.map(str::to_owned),
        message: finding.message.clone(),
        severity,
        confidence: finding.confidence,
        accepted: false,
        low_confidence: false,
        origin: None,
        fragments,
        related: finding.related.clone(),
        frequency: finding
            .frequency
            .as_ref()
            .map(|frequency| super::run_results::Frequency {
                count: frequency.occurrences.len(),
                occurrences: Some(frequency.occurrences.clone()),
                words: frequency.words,
                rate: frequency.rate,
                per: frequency.policy.per(),
                maximum: frequency.policy.maximum(),
                exceeded: frequency.exceeded,
            }),
        fix: finding.fix.clone(),
    })
}

/// Finalize a built-in check batch through the shared run contract.
/// Mapping failures remain visible beside successfully grounded findings.
#[must_use]
pub fn checks(
    document: &(impl TextSource + ?Sized),
    selected: &[&str],
    report: crate::rules::CheckResult,
    planned: bool,
) -> super::run_results::RunReport {
    let mut artifact = begin(document, selected);
    append(&mut artifact, document, report);
    finish(artifact, planned)
}

pub(crate) fn begin(
    document: &(impl TextSource + ?Sized),
    selected: &[&str],
) -> super::run_results::ArtifactAccumulator {
    use super::run_results::{ArtifactAccumulator, Failure};
    let mut artifact = ArtifactAccumulator::new(
        "<input>".into(),
        format!("builtin-checks-v1:{selected:?}"),
        selected
            .iter()
            .map(|id| str::to_owned(id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    );
    for id in selected {
        if let Err(message) = crate::rule_id::RuleId::new(id) {
            artifact.fail(Failure {
                extension: (*id).into(),
                message,
            });
        }
    }
    match document.original_snapshot() {
        Ok(snapshot) => artifact.capture_snapshot(snapshot),
        Err(message) => artifact.fail(Failure {
            extension: "input".into(),
            message,
        }),
    }
    artifact
}

pub(crate) fn finish(
    mut artifact: super::run_results::ArtifactAccumulator,
    planned: bool,
) -> super::run_results::RunReport {
    for id in artifact.selected().to_vec() {
        artifact.mark_returned(&id);
    }
    if planned {
        artifact.clear_completion();
    }
    super::run_results::RunReport::new(vec![artifact.finish()], planned)
}

pub(super) fn errors(
    artifact: &mut super::run_results::ArtifactAccumulator,
    errors: impl IntoIterator<Item = super::ExecutionError>,
) {
    for error in errors {
        let affected: Vec<_> = if let Some(local) = &error.local {
            local.rule_ids.iter().map(|id| str::to_owned(id)).collect()
        } else if let Some(context) = &error.context {
            vec![str::to_owned(&context.rule_id)]
        } else {
            artifact.selected().to_vec()
        };
        for id in affected
            .iter()
            .map(String::as_str)
            .chain(affected.is_empty().then_some("input"))
        {
            artifact.fail(super::run_results::Failure {
                extension: id.into(),
                message: error.to_string(),
            });
        }
        artifact.extend_execution_errors([error]);
    }
}

pub(super) fn append(
    artifact: &mut super::run_results::ArtifactAccumulator,
    document: &(impl TextSource + ?Sized),
    report: crate::rules::CheckResult,
) {
    artifact.extend_claim_analyses(report.claim_analyses);
    errors(artifact, report.errors);
    capture_findings(artifact, document, report.findings);
}

fn capture_findings(
    artifact: &mut super::run_results::ArtifactAccumulator,
    document: &(impl TextSource + ?Sized),
    findings: impl IntoIterator<Item = Finding>,
) {
    for finding in findings {
        let severity = artifact.finding_policy().severity(&finding.rule_id);
        let id = finding.rule_id.to_string();
        match diagnostic_for(document, &finding, severity) {
            Ok(finding) => artifact.push_finding(&id, finding),
            Err(message) => artifact.fail(super::run_results::Failure {
                extension: id,
                message,
            }),
        }
    }
}

pub(super) fn visual(finding: &crate::visual::VisualFinding) -> Result<Diagnostic, String> {
    let message = format!(
        "Possible issue: {} (probability {:.2}); review the whole image.",
        finding.description, finding.probability
    );
    let mut item = fragment(&message, 0..message.len())?;
    item.evidence = evidence::Evidence::new(
        evidence::Representation::new(
            finding.snapshot.clone(),
            &message,
            evidence::RepresentationKind::ImagePixels,
            "whole-image visual judgment",
        ),
        &message,
        0..message.len(),
        evidence::Precision::WholeArtifact,
        vec![evidence::Location::Pixels {
            bounds: finding.bounds,
            confidence: None,
        }],
    )?;
    Ok(Diagnostic {
        producer: super::run_results::Producer::Builtin,
        rule_id: finding.rule_id.to_string(),
        check_id: Some(finding.check_id.into()),
        severity: Severity::Error,
        confidence: Some(finding.probability),
        accepted: false,
        low_confidence: false,
        origin: None,
        related: Vec::new(),
        frequency: None,
        message,
        fragments: vec![item],
        fix: None,
    })
}

pub(super) fn begin_snapshot(
    selected: &[&str],
    snapshot: evidence::Snapshot,
) -> super::run_results::ArtifactAccumulator {
    let mut artifact = super::run_results::ArtifactAccumulator::new(
        "<input>".into(),
        format!("builtin-checks-v1:{selected:?}"),
        selected
            .iter()
            .map(|id| str::to_owned(id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    );
    for id in selected {
        if let Err(message) = crate::rule_id::RuleId::new(id) {
            artifact.fail(super::run_results::Failure {
                extension: (*id).into(),
                message,
            });
        }
    }
    artifact.capture_snapshot(snapshot);
    artifact
}

pub(crate) fn rule_policy(
    rules: &[crate::rules::Rule],
) -> crate::finding_management::FindingPolicy {
    crate::finding_management::FindingPolicy::new(
        rules
            .iter()
            .map(|rule| (rule.id().to_owned(), rule.metadata().default_severity()))
            .collect(),
        rules
            .iter()
            .filter_map(|rule| {
                rule.metadata()
                    .default_confidence_threshold()
                    .map(|threshold| (rule.id().to_owned(), threshold))
            })
            .collect(),
    )
}

/// Borrowed capture context; the accumulator owns every emitted result.
pub(crate) struct CheckSink<'a> {
    artifact: &'a mut super::run_results::ArtifactAccumulator,
    document: &'a dyn TextSource,
    address: Option<&'a crate::artifacts::structured::RecordLocation>,
    error_scope: Option<super::LocalFailureContext>,
}
impl<'a> CheckSink<'a> {
    pub(crate) fn new(
        document: &'a dyn TextSource,
        artifact: &'a mut super::run_results::ArtifactAccumulator,
    ) -> Self {
        Self {
            artifact,
            document,
            address: None,
            error_scope: None,
        }
    }
    pub(crate) fn for_field(
        mut self,
        address: &'a crate::artifacts::structured::RecordLocation,
        snapshot: &evidence::Snapshot,
        rule: &str,
    ) -> Self {
        self.address = Some(address);
        self.error_scope = Some(super::LocalFailureContext {
            artifact: snapshot.clone(),
            stage: super::AnalysisStage::Evaluation,
            rule_ids: vec![rule.to_owned()],
        });
        self
    }
    pub(crate) fn findings(&mut self, findings: impl IntoIterator<Item = Finding>) {
        let findings = findings.into_iter().map(|mut finding| {
            if let Some(address) = self.address {
                finding.structured = Some(address.clone());
            }
            finding
        });
        capture_findings(self.artifact, self.document, findings);
    }
    pub(crate) fn error(&mut self, mut error: super::ExecutionError) {
        if error.context.is_none()
            && let Some(scope) = &self.error_scope
        {
            error.local = Some(scope.clone());
        }
        errors(self.artifact, [error]);
    }
    /// Capture a batch before deciding whether dependent finalization is sound.
    pub(crate) fn append_complete(&mut self, result: crate::rules::CheckResult) -> bool {
        let failures = self.artifact.failures().len();
        self.append(result);
        self.artifact.failures().len() == failures
    }
    pub(crate) fn append(&mut self, mut result: crate::rules::CheckResult) {
        if let Some(address) = self.address {
            for analysis in &mut result.claim_analyses {
                analysis.structured = Some(address.clone());
                if address.coarse {
                    for evaluation in &mut analysis.evaluations {
                        for evidence in evaluation.evidence.iter_mut().flatten() {
                            evidence.coarse();
                        }
                    }
                }
            }
        }
        self.artifact.extend_claim_analyses(result.claim_analyses);
        for error in result.errors {
            self.error(error);
        }
        self.findings(result.findings);
    }
}
