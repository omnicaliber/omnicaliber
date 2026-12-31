//! Convert source-backed findings once, before baseline policy or reporting.
use super::run_results::{Diagnostic, Fragment};
use crate::artifacts::{
    evidence,
    text::{SourceIndex, TextSource},
};
use crate::execution::{Finding, RelatedLocation};
use crate::severity::Severity;
use std::{ops::Range, sync::Arc};

struct Source<'a>(&'a str);
impl TextSource for Source<'_> {
    fn resolve_evidence(&self, span: Range<usize>) -> Result<evidence::Evidence, String> {
        evidence::source(self.0, span)
    }
    fn source(&self) -> &str {
        self.0
    }
}

/// Captures fragments of one source. It reads the whole source at most once,
/// however many fragments a check reports.
pub(crate) struct Fragments<'a> {
    source: &'a str,
    index: SourceIndex,
}

impl<'a> Fragments<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        Self {
            source,
            index: SourceIndex::default(),
        }
    }

    /// Capture original evidence and its line-relative baseline context.
    ///
    /// # Errors
    /// Rejects invalid source spans and UTF-8 boundaries.
    pub(crate) fn capture(&self, span: Range<usize>) -> Result<Fragment, String> {
        let evidence = self.index.evidence(self.source, span.clone())?;
        self.with_evidence(span, evidence)
    }

    fn with_evidence(
        &self,
        span: Range<usize>,
        evidence: evidence::Evidence,
    ) -> Result<Fragment, String> {
        let source = self.source;
        let excerpt = source
            .get(span.clone())
            .ok_or("invalid source evidence span")?;
        let position = self
            .index
            .position(source, span.start)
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
        let context = &source[start..end];
        Ok(Fragment {
            path: None,
            source: "primary".into(),
            evidence,
            structured: None,
            excerpt: excerpt.into(),
            context: context.into(),
            context_occurrences: self.index.occurrences(source, context),
            context_span: (span.start - start)..(span.end - start),
            span,
            line: position.line,
            column: position.column,
        })
    }
}

/// Capture one fragment. Use `Fragments` for several from one source.
///
/// # Errors
/// Rejects invalid source spans and UTF-8 boundaries.
pub fn fragment(source: &str, span: Range<usize>) -> Result<Fragment, String> {
    Fragments::new(source).capture(span)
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
    diagnostic_from(
        &Fragments::new(document.source()),
        document,
        finding,
        severity,
    )
}

/// [`diagnostic_for`] with the `fragments` of the document's source, which a
/// caller with several findings keeps.
pub(super) fn diagnostic_from(
    fragments: &Fragments<'_>,
    document: &(impl TextSource + ?Sized),
    finding: &Finding,
    severity: Severity,
) -> Result<Diagnostic, String> {
    let capture = |span: Range<usize>, coarse: bool| {
        // Reject an invalid span before the document resolves it.
        fragments
            .source
            .get(span.clone())
            .ok_or("invalid source evidence span")?;
        let evidence = document.resolve_evidence(span.clone())?;
        let mut item = fragments.with_evidence(span, evidence)?;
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
    let mut diagnostic = Diagnostic::new(
        super::run_results::Producer::Builtin,
        finding.rule_id.clone(),
        finding.message.clone(),
        fragments,
    )?
    .with_severity(severity);
    diagnostic.finding_code = finding.finding_code.as_deref().map(str::to_owned);
    diagnostic
        .reference_type
        .clone_from(&finding.reference_type);
    diagnostic.confidence = finding.confidence;
    diagnostic.related.clone_from(&finding.related);
    diagnostic.frequency =
        finding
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
            });
    diagnostic.fix.clone_from(&finding.fix);
    Ok(diagnostic)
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
    use super::run_results::{Failure, FailureSubject};
    let mut artifact = select(selected);
    match document.original_snapshot() {
        Ok(snapshot) => artifact.capture_snapshot(snapshot),
        Err(message) => artifact.fail(Failure::stage(FailureSubject::Input, message)),
    }
    artifact
}

/// Record text that an adapter left out of a selected rule's input.
pub(super) fn unread(
    artifact: &mut super::run_results::ArtifactAccumulator,
    source: &str,
    regions: &[crate::artifacts::prose::UnreadRegion],
) {
    let index = SourceIndex::default();
    artifact.extend_unread(regions.iter().filter_map(|region| {
        let position = index.position(source, region.span.start)?;
        Some(super::run_results::UnreadText {
            location: super::run_results::FailureLocation {
                span: region.span.clone(),
                line: position.line,
                column: position.column,
            },
            reason: region.reason.clone(),
        })
    }));
}

/// Start a built-in capture, recording malformed identities as selection failures
/// rather than selecting them.
fn select(selected: &[&str]) -> super::run_results::ArtifactAccumulator {
    super::run_results::ArtifactAccumulator::select(
        "<input>".into(),
        "builtin-checks-v1",
        selected.iter().collect::<std::collections::BTreeSet<_>>(),
    )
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

/// Record host or extraction errors, which carry no position in a document.
pub(super) fn errors(
    artifact: &mut super::run_results::ArtifactAccumulator,
    errors: impl IntoIterator<Item = super::ExecutionError>,
) {
    errors_in(artifact, &Fragments::new(""), errors);
}

/// Execution errors for mistakes in the document's suppression comments, from
/// [`Suppressions::errors`](crate::finding_management::suppressions::Suppressions::errors).
pub(crate) fn directive_errors(
    document: &(impl TextSource + ?Sized),
    mistakes: Vec<crate::finding_management::suppressions::DirectiveError>,
) -> Vec<super::ExecutionError> {
    mistakes
        .into_iter()
        .map(|error| super::ExecutionError {
            local: Some(super::LocalFailureContext {
                artifact: document
                    .original_snapshot()
                    .unwrap_or_else(|_| evidence::Snapshot::new(document.source().as_bytes())),
                stage: super::AnalysisStage::Suppressions,
                rule_ids: Vec::new(),
            }),
            stopped: Some(Box::new(super::results::Stopped {
                span: error.span,
                status: super::run_results::OutcomeStatus::Failed,
                detail: None,
                related: Vec::new(),
            })),
            ..super::ExecutionError::from(error.message)
        })
        .collect()
}

/// Mistakes in the suppression comments that `rules` read. Without a rule,
/// nothing reads them, and they hide nothing.
pub(crate) fn mistakes_for(
    document: &(impl TextSource + ?Sized),
    suppressions: &crate::finding_management::suppressions::Suppressions,
    rules: &[crate::rule_definition::ConfiguredRule],
) -> Vec<super::ExecutionError> {
    if rules.is_empty() {
        return Vec::new();
    }
    let known = crate::rule_definition::known_rules(rules);
    directive_errors(document, suppressions.errors(known))
}

/// Record errors whose spans, when present, are positions in the source of
/// `fragments`.
pub(super) fn errors_in(
    artifact: &mut super::run_results::ArtifactAccumulator,
    fragments: &Fragments<'_>,
    errors: impl IntoIterator<Item = super::ExecutionError>,
) {
    for error in errors {
        if let Some(local) = &error.local
            && local.stage == super::AnalysisStage::Suppressions
        {
            artifact.fail(
                super::run_results::Failure::stage(
                    super::run_results::FailureSubject::Suppressions,
                    error.message.clone(),
                )
                .stopped_by(&error, fragments),
            );
            artifact.extend_execution_errors([error]);
            continue;
        }
        let affected: Vec<_> = if let Some(local) = &error.local {
            local.rule_ids.clone()
        } else if let Some(context) = &error.context {
            vec![str::to_owned(&context.rule_id)]
        } else {
            artifact
                .selected()
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        if affected.is_empty() {
            artifact.fail(super::run_results::Failure::stage(
                super::run_results::FailureSubject::Input,
                error.to_string(),
            ));
        }
        for id in affected {
            artifact.fail(match crate::rule_id::RuleId::new(&id) {
                Ok(id) => super::run_results::Failure::rule(id, error.to_string())
                    .stopped_by(&error, fragments),
                Err(invalid) => super::run_results::Failure::stage(
                    super::run_results::FailureSubject::Selection,
                    format!("{invalid}: {error}"),
                ),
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
    artifact.extend_selections(report.target_selections);
    artifact.extend_claim_analyses(report.claim_analyses);
    unread(artifact, document.source(), &report.unread);
    let fragments = Fragments::new(document.source());
    errors_in(artifact, &fragments, report.errors);
    capture_findings(artifact, &fragments, document, report.findings, None);
}

fn capture_findings(
    artifact: &mut super::run_results::ArtifactAccumulator,
    fragments: &Fragments<'_>,
    document: &(impl TextSource + ?Sized),
    findings: impl IntoIterator<Item = Finding>,
    peer: Option<(&str, &str)>,
) {
    for finding in findings {
        let severity = artifact.finding_policy().severity(&finding.rule_id);
        match diagnostic_from(fragments, document, &finding, severity) {
            Ok(mut diagnostic) => {
                if let Some((path, source)) = peer {
                    for fragment in diagnostic.fragments_mut() {
                        fragment.path = Some(path.to_owned());
                        source.clone_into(&mut fragment.source);
                    }
                }
                artifact.push_finding(&finding.rule_id, diagnostic);
            }
            Err(message) => artifact.fail(super::run_results::Failure::rule(
                finding.rule_id.clone(),
                message,
            )),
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
    let mut diagnostic = Diagnostic::new(
        super::run_results::Producer::Builtin,
        finding.rule_id.clone(),
        message,
        vec![item],
    )?;
    diagnostic.finding_code = Some(finding.finding_code.into());
    diagnostic.confidence = Some(finding.probability);
    Ok(diagnostic)
}

pub(super) fn begin_snapshot(
    selected: &[&str],
    snapshot: evidence::Snapshot,
) -> super::run_results::ArtifactAccumulator {
    let mut artifact = select(selected);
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
    fragments: Arc<Fragments<'a>>,
    address: Option<&'a crate::artifacts::structured::RecordLocation>,
    error_scope: Option<super::LocalFailureContext>,
}
impl<'a> CheckSink<'a> {
    pub(crate) fn new(
        document: &'a dyn TextSource,
        artifact: &'a mut super::run_results::ArtifactAccumulator,
    ) -> Self {
        let fragments = Arc::new(Fragments::new(document.source()));
        Self::sharing(document, artifact, &fragments)
    }
    /// A sink for one part of a source whose parts share `fragments`.
    pub(crate) fn sharing(
        document: &'a dyn TextSource,
        artifact: &'a mut super::run_results::ArtifactAccumulator,
        fragments: &Arc<Fragments<'a>>,
    ) -> Self {
        Self {
            artifact,
            document,
            fragments: Arc::clone(fragments),
            address: None,
            error_scope: None,
        }
    }
    /// Report the text that `prose` left out, unless no rule here reads prose.
    pub(crate) fn unread(
        &mut self,
        prose: &crate::artifacts::prose::ProseView,
        rules: &[crate::rules::Rule],
    ) {
        // Suppression checks declare prose but judge directives, not text.
        let reads_prose = rules.iter().any(|rule| {
            rule.metadata().analysis == crate::rules::catalog::Analysis::Prose
                && !matches!(
                    rule.executor(),
                    super::rule_executor::Executor::SuppressionFinalizer(_)
                )
        });
        if reads_prose {
            unread(self.artifact, self.document.source(), prose.unread());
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
    pub(crate) fn forbidden(
        &mut self,
        suppressions: &crate::finding_management::suppressions::Suppressions,
    ) -> bool {
        self.artifact.has_directives |= suppressions.has_directives();
        let mut violations = suppressions.forbidden().peekable();
        if violations.peek().is_none() {
            return false;
        }
        let id = self.artifact.select_suppression_policy();
        for violation in violations {
            let rule = violation.rule;
            let span = violation.words;
            let result = self.document.resolve_evidence(span.clone())
                .and_then(|evidence| self.fragments.with_evidence(span, evidence))
                .and_then(|fragment| Diagnostic::new(
                    super::run_results::Producer::Builtin,
                    id.clone(),
                    format!("This comment cannot disable {rule}. Remove the directive or name only rules that allow inline suppression."),
                    vec![fragment],
                ));
            match result {
                Ok(mut finding) => {
                    // A baseline for one rule must not excuse another at the same comment.
                    finding.finding_code = Some(rule.to_owned());
                    let deletion = violation.deletion.and_then(|span| {
                        crate::finding_management::suppressions::deletion_fix(
                            self.document.source(),
                            span,
                        )
                    });
                    if let Some(fix) = deletion {
                        finding.suppression_fix(fix, violation.unconfirmed);
                    }
                    self.artifact.push_finding(&id, finding);
                }
                Err(message) => self
                    .artifact
                    .fail(super::run_results::Failure::rule(id.clone(), message)),
            }
        }
        true
    }

    pub(super) fn peer_findings(
        &mut self,
        rule: &str,
        peer: &super::linked_source::LinkedFile,
        display: &str,
        findings: Vec<Finding>,
    ) -> bool {
        let failures = self.artifact.failures().len();
        let batch = super::rule_executor::bind_identity(
            crate::rules::CheckResult {
                findings,
                ..Default::default()
            },
            rule,
        );
        for error in batch.errors {
            self.error(error);
        }
        let document = super::linked_source::Text::new(&peer.text);
        let fragments = Fragments::new(&peer.text);
        capture_findings(
            self.artifact,
            &fragments,
            &document,
            batch.findings,
            Some((display, &peer.path)),
        );
        self.artifact.failures().len() == failures
    }

    pub(crate) fn findings(&mut self, findings: impl IntoIterator<Item = Finding>) {
        let findings = findings.into_iter().map(|mut finding| {
            if let Some(address) = self.address {
                finding.structured = Some(address.clone());
            }
            finding
        });
        capture_findings(
            self.artifact,
            &self.fragments,
            self.document,
            findings,
            None,
        );
    }
    pub(crate) fn error(&mut self, mut error: super::ExecutionError) {
        if error.context.is_none()
            && let Some(scope) = &self.error_scope
        {
            error.local = Some(scope.clone());
        }
        errors_in(self.artifact, &self.fragments, [error]);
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
        self.artifact.extend_selections(result.target_selections);
        self.artifact.extend_claim_analyses(result.claim_analyses);
        for error in result.errors {
            self.error(error);
        }
        unread(self.artifact, self.document.source(), &result.unread);
        self.findings(result.findings);
    }
}
