//! Ground semantic operands through any prose adapter before revision matching.
use std::{collections::BTreeSet, ops::Range};

use crate::artifacts::{
    evidence::{Location, Snapshot},
    prose::ProseView,
    revisions::{Anchor, DocumentId, Evaluation, LocatedFragment, Occurrence, Revision},
    text::ProseArtifact,
};
use crate::severity::Severity;

use super::run_results::Diagnostic;

/// One necessary semantic operand in the adapter's decoded prose coordinates.
#[derive(Clone, Debug)]
pub struct Operand {
    /// Stable role within the rule, such as requirement or verification.
    pub role: String,
    /// Nonempty UTF-8 range in `ProseArtifact::prose().text()`.
    pub span: Range<usize>,
}

/// A rule result whose operands may come from an intermediate semantic overlay.
#[derive(Clone, Debug)]
pub struct SemanticFinding {
    /// Snapshot-local occurrence ID; callers must not reuse it within a revision.
    pub id: String,
    /// Rule-selected severity, excluded from correspondence.
    pub severity: Severity,
    /// Explanation for the current result, excluded from matching.
    pub message: String,
    /// Every necessary primary and supporting operand, in stable role order.
    pub operands: Vec<Operand>,
}

/// Grounded diagnostics and their matching contract, retaining partial failures.
#[derive(Debug)]
pub struct CapturedRevision {
    /// Original identity, input-wide evidence census, and evaluation coverage.
    pub revision: Revision,
    /// One diagnostic per valid occurrence, in the same order as the revision.
    pub findings: Vec<Diagnostic>,
}

/// Ground a complete rule result through a source, PDF, DOCX, OCR, or audio adapter.
///
/// Counts include overlapping occurrences in the entire eligible prose view.
/// The caller supplies logical identity, extractor/semantic revisions, completeness,
/// and all dependencies. Missing or invalid operands become failures, while valid
/// sibling findings remain reportable. Coverage of excluded content is never inferred.
#[must_use]
pub fn capture(
    artifact: &(impl ProseArtifact + ?Sized),
    original: &Snapshot,
    document: DocumentId,
    evaluation: Evaluation,
    findings: &[SemanticFinding],
    failures: Vec<String>,
) -> CapturedRevision {
    let prose = artifact.prose();
    let representation = format!(
        "{}:{}",
        Snapshot::new(artifact.source().as_bytes()).digest(),
        Snapshot::new(prose.text().as_bytes()).digest()
    );
    let mut revision = Revision {
        document,
        snapshot: original.digest().into(),
        representation,
        evaluations: Vec::new(),
        occurrences: Vec::new(),
        failures,
    };
    let mut diagnostics = Vec::new();
    let mut ids = BTreeSet::new();
    for finding in findings {
        if finding.id.is_empty() || !ids.insert(&finding.id) {
            revision
                .failures
                .push("missing or duplicate semantic occurrence ID".into());
            continue;
        }
        match ground(artifact, &prose, original, &evaluation, finding) {
            Ok((occurrence, diagnostic)) => {
                revision.occurrences.push(occurrence);
                diagnostics.push(diagnostic);
            }
            Err(error) => revision.failures.push(format!("{}: {error}", finding.id)),
        }
    }
    revision.evaluations.push(evaluation);
    CapturedRevision {
        revision,
        findings: diagnostics,
    }
}

fn ground(
    artifact: &(impl ProseArtifact + ?Sized),
    prose: &ProseView,
    original: &Snapshot,
    evaluation: &Evaluation,
    finding: &SemanticFinding,
) -> Result<(Occurrence, Diagnostic), String> {
    if finding.operands.is_empty() {
        return Err("semantic finding has no operands".into());
    }
    let mut anchors = Vec::new();
    let mut positions = Vec::new();
    let mut locations = Vec::new();
    let mut fragments = Vec::new();
    for operand in &finding.operands {
        if operand.role.is_empty() {
            return Err("semantic operand has no role".into());
        }
        let mapped = prose
            .occurrence(operand.span.clone())
            .map_err(|e| e.to_string())?;
        let text = &prose.text()[operand.span.clone()];
        let mut stories = BTreeSet::new();
        for span in mapped.spans {
            let evidence = artifact.resolve_evidence(span.clone())?;
            if evidence.representation().original() != original {
                return Err("operand mapping belongs to a different original snapshot".into());
            }
            for location in evidence.locations() {
                if let Location::DerivedNode { node, .. } = location {
                    stories.insert(node.story.clone());
                }
            }
            let mut fragment = super::capture::fragment(artifact.source(), span.clone())?;
            fragment.source.clone_from(&operand.role);
            fragment.evidence = evidence;
            locations.push(LocatedFragment {
                role: operand.role.clone(),
                span: span.clone(),
                excerpt: fragment.excerpt.clone(),
                precision: fragment.evidence.precision(),
                locations: fragment.evidence.locations().to_vec(),
            });
            fragments.push(fragment);
        }
        positions.push(operand.span.clone());
        anchors.push(Anchor {
            role: operand.role.clone(),
            story: serde_json::to_string(&stories).map_err(|e| e.to_string())?,
            text: text.into(),
            occurrences: prose
                .text()
                .char_indices()
                .filter(|(start, _)| prose.text()[*start..].starts_with(text))
                .count(),
        });
    }
    Ok((
        Occurrence {
            id: finding.id.clone(),
            evaluation: evaluation.clone(),
            anchors,
            positions,
            locations,
            message: finding.message.clone(),
        },
        Diagnostic {
            producer: super::run_results::Producer::Native,
            rule_id: evaluation.check.clone(),
            check_id: None,
            message: finding.message.clone(),
            severity: finding.severity,
            confidence: None,
            accepted: false,
            low_confidence: false,
            origin: None,
            fragments,
            related: Vec::new(),
            frequency: None,
            fix: None,
        },
    ))
}
