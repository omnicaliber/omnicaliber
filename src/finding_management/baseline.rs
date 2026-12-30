//! Versioned, lossless finding fingerprints for the command-line baseline.
pub mod diff;
mod usage;

use std::{collections::BTreeMap, ops::Range};

use crate::{artifacts::text::TextSource, execution::Finding};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::revisions::{
    Acceptance, Anchor, Comparison, DocumentId, Evaluation, Occurrence, Revision,
};

/// Version-4 accepted occurrences with retained predecessor evidence.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    version: u8,
    entries: BTreeMap<String, Acceptance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    file_set_scopes: BTreeMap<String, String>,
}

// Store the identity itself rather than a digest: inspectable and collision-free.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Fingerprint {
    rule: String,
    check: Option<String>,
    evidence: Vec<Evidence>,
    /// Identities of cross-artifact related locations, which have no span in the
    /// inspected document. Skipped when empty so findings without cross-artifact
    /// relations keep their original digests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cross_artifact: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Evidence {
    source: String,
    context: String,
    start: usize,
    end: usize,
}

impl Baseline {
    /// Capture all findings after complete evaluation. Files without findings get
    /// no entry, because they have nothing to accept.
    ///
    /// # Errors
    /// Rejects incomplete runs, invalid evidence, or conflicting snapshots of the
    /// same artifact.
    pub fn from_report(report: &crate::execution::run_results::RunReport) -> Result<Self, String> {
        if report.completion() != crate::execution::run_results::Completion::Complete
            || report.planned()
        {
            return Err("cannot generate a baseline from incomplete or planned work".into());
        }
        let mut baseline = Self::empty();
        let mut copies = BTreeMap::new();
        for artifact in report.artifacts() {
            let findings = artifact.baseline_findings();
            let revision = report_revision(artifact, &findings, None)?;
            let entry = baseline
                .entries
                .entry(artifact.path().clone())
                .or_insert_with(|| Acceptance {
                    version: 1,
                    revision: Revision {
                        occurrences: Vec::new(),
                        evaluations: Vec::new(),
                        ..revision.clone()
                    },
                    accepted: std::collections::BTreeSet::new(),
                });
            if entry.revision.snapshot != revision.snapshot
                || entry.revision.document != revision.document
                || entry.revision.representation != revision.representation
            {
                return Err("baseline artifact has conflicting capture identities".into());
            }
            entry.revision.evaluations.extend(revision.evaluations);
            for (mut occurrence, finding) in revision.occurrences.into_iter().zip(findings.iter()) {
                let key = digest(
                    &serde_json::to_vec(&(&occurrence.evaluation.check, &occurrence.anchors))
                        .map_err(|e| e.to_string())?,
                );
                let copy = copies
                    .entry((artifact.path(), key.clone()))
                    .or_insert(0_usize);
                occurrence.id = format!("{key}:{copy}");
                *copy += 1;
                if artifact.revision().is_none()
                    && occurrence.anchors.iter().all(|a| a.occurrences == 1)
                {
                    occurrence.positions.clear();
                }
                if !finding.low_confidence() {
                    entry.accepted.insert(occurrence.id.clone());
                }
                entry.revision.occurrences.push(occurrence);
            }
        }
        for entry in baseline.entries.values_mut() {
            entry.revision.evaluations.sort();
            entry.revision.evaluations.dedup();
        }
        // Validate clean files before dropping them, so that an incomplete or
        // conflicting revision is an error even when it has no findings.
        baseline.validate()?;
        for entry in baseline.entries.values_mut() {
            retain_finding_checks(&mut entry.revision);
        }
        baseline
            .entries
            .retain(|_, entry| !entry.revision.occurrences.is_empty());
        baseline.capture_scopes(report);
        Ok(baseline)
    }

    /// Store explicit logical identity, scopes, and selected acceptances, replacing
    /// any entry at `path`. A revision without occurrences leaves no entry.
    ///
    /// # Errors
    /// Rejects incomplete evaluations or unknown accepted IDs.
    pub fn insert_revision(
        &mut self,
        path: &str,
        revision: Revision,
        accepted: std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        if self
            .entries
            .iter()
            .any(|(other, entry)| other != path && entry.revision.document == revision.document)
        {
            return Err("duplicate logical document in baseline".into());
        }
        validate_rule_identities(&revision)?;
        let mut entry = Acceptance::new(revision, accepted)?;
        retain_finding_checks(&mut entry.revision);
        if entry.revision.occurrences.is_empty() {
            self.entries.remove(path);
        } else {
            self.entries.insert(path.into(), entry);
        }
        Ok(())
    }

    /// Match an explicit revision, including caller-authorized renames.
    ///
    /// # Errors
    /// Rejects invalid revisions.
    pub fn apply_revision(&self, revision: &Revision) -> Result<Comparison, String> {
        if let Some(entry) = self
            .entries
            .values()
            .find(|e| e.revision.document == revision.document)
        {
            return entry.apply(revision);
        }
        let mut empty = revision.clone();
        empty.occurrences.clear();
        super::revisions::compare(&empty, revision, &std::collections::BTreeSet::new())
    }

    /// Apply correspondence without removing findings, failures, or prior evidence.
    ///
    /// # Errors
    /// Rejects invalid captured evidence or mismatched explicit revision records.
    pub fn apply(
        &self,
        report: &mut crate::execution::run_results::RunReport,
    ) -> Result<(), String> {
        let mut documents = std::collections::BTreeSet::new();
        let comparisons = report
            .artifacts()
            .iter()
            .map(|artifact| {
                let predecessor = self.entries.values().find(|entry| {
                    entry.revision.document.namespace == "path"
                        && entry.revision.document.id == *artifact.path()
                });
                let revision = report_revision(
                    artifact,
                    &artifact.baseline_findings(),
                    predecessor.map(|entry| &entry.revision),
                )?;
                if !documents.insert(revision.document.clone()) {
                    return Err("duplicate logical document in current run".into());
                }
                self.apply_revision(&revision)
            })
            .collect::<Result<Vec<_>, String>>()?;
        report.apply_comparisons(comparisons)
    }

    /// Decode strict version-4 records; no old-format migration.
    ///
    /// # Errors
    /// Rejects malformed records and unsupported versions.
    pub fn from_json(source: &str) -> Result<Self, String> {
        let result: Self = serde_json::from_str(source).map_err(|e| e.to_string())?;
        result.validate()?;
        Ok(result)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 4 {
            return Err(format!("unsupported baseline version {}", self.version));
        }
        let mut documents = std::collections::BTreeSet::new();
        for entry in self.entries.values() {
            validate_rule_identities(&entry.revision)?;
            if !documents.insert(&entry.revision.document) {
                return Err("duplicate logical document in baseline".into());
            }
            Acceptance::from_json(&serde_json::to_string(entry).map_err(|e| e.to_string())?)?;
        }
        Ok(())
    }

    /// Serialize accepted evidence and the complete predecessor census.
    ///
    /// # Errors
    /// Returns JSON serialization errors.
    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self).map_err(|e| e.to_string())
    }

    /// Create an empty version-4 baseline.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            version: 4,
            file_set_scopes: BTreeMap::new(),
            entries: BTreeMap::new(),
        }
    }

    /// Record a source occurrence. Call for every unsuppressed finding before matching.
    pub fn record(
        &mut self,
        path: &str,
        document: &(impl TextSource + ?Sized),
        finding: &Finding,
        semantics: &str,
    ) {
        let revision = source_revision(path, document, std::slice::from_ref(finding), semantics);
        let entry = self
            .entries
            .entry(path.into())
            .or_insert_with(|| Acceptance {
                version: 1,
                revision: Revision {
                    occurrences: Vec::new(),
                    ..revision.clone()
                },
                accepted: std::collections::BTreeSet::new(),
            });
        let mut occurrence = revision.occurrences[0].clone();
        occurrence.id = format!(
            "{}:{}",
            entry.revision.snapshot,
            entry.revision.occurrences.len()
        );
        if !entry.revision.evaluations.contains(&occurrence.evaluation) {
            entry
                .revision
                .evaluations
                .push(occurrence.evaluation.clone());
        }
        entry.accepted.insert(occurrence.id.clone());
        entry.revision.occurrences.push(occurrence);
    }

    /// Match a complete source finding set atomically so duplicates remain visible.
    ///
    /// # Errors
    /// Rejects invalid evidence contracts.
    pub fn match_findings(
        &self,
        path: &str,
        document: &(impl TextSource + ?Sized),
        findings: &[Finding],
        semantics: &str,
    ) -> Result<Vec<bool>, String> {
        let revision = source_revision(path, document, findings, semantics);
        Ok(self
            .apply_revision(&revision)?
            .matches
            .iter()
            .map(|m| m.accepted)
            .collect())
    }
}

// Run after validation and merging. A conflicting evaluation of the same
// check can block transfer even when it produced no occurrence of its own.
fn retain_finding_checks(revision: &mut Revision) {
    let checks: std::collections::BTreeSet<_> = revision
        .occurrences
        .iter()
        .map(|item| &item.evaluation.check)
        .collect();
    revision
        .evaluations
        .retain(|scope| checks.contains(&scope.check));
}

fn validate_rule_identities(revision: &Revision) -> Result<(), String> {
    for evaluation in &revision.evaluations {
        let check = &evaluation.check;
        if let Some((length, rest)) = check.split_once(':')
            && let Ok(length) = length.parse::<usize>()
        {
            let rule = rest
                .get(..length)
                .ok_or("invalid baseline rule identity length")?;
            let suffix = rest
                .get(length..)
                .ok_or("invalid baseline check identity")?;
            if suffix != "-" && !suffix.starts_with('+') {
                return Err("invalid baseline check identity suffix".into());
            }
            crate::rule_id::RuleId::new(rule)
                .map_err(|error| format!("baseline contains an invalid or retired rule identity: {error}; regenerate it from a complete run"))?;
        } else if check.starts_with("builtin/") {
            return Err(
                "baseline contains the retired builtin scope; regenerate it from a complete run"
                    .into(),
            );
        }
    }
    Ok(())
}

fn check_identity(rule: &str, check: Option<&str>) -> String {
    format!(
        "{}:{rule}{}",
        rule.len(),
        check.map_or_else(|| "-".into(), |id| format!("+{id}"))
    )
}

fn evaluation(check: String) -> Evaluation {
    Evaluation {
        check,
        semantics: "source-check-v1".into(),
        extraction: "source-lines-v1".into(),
        scope: "source".into(),
        complete: true,
        absence_complete: true,
    }
}

fn occurrence(
    identity: Fingerprint,
    id: String,
    message: String,
    counts: Vec<usize>,
) -> Occurrence {
    let check = check_identity(&identity.rule, identity.check.as_deref());
    let mut anchors: Vec<_> = identity
        .evidence
        .into_iter()
        .zip(counts)
        .map(|(e, count)| Anchor {
            role: e.source,
            story: "source".into(),
            text: format!("{}:{}:{}", e.start, e.end, e.context),
            occurrences: count,
        })
        .collect();
    anchors.extend(identity.cross_artifact.into_iter().map(|text| Anchor {
        role: "related-artifact".into(),
        story: "external".into(),
        text,
        occurrences: 1,
    }));
    Occurrence {
        id,
        evaluation: evaluation(check),
        anchors,
        locations: Vec::new(),
        positions: Vec::new(),
        message,
    }
}

fn source_revision(
    path: &str,
    document: &(impl TextSource + ?Sized),
    findings: &[Finding],
    semantics: &str,
) -> Revision {
    let snapshot = crate::artifacts::evidence::Snapshot::new(document.source().as_bytes())
        .digest()
        .to_owned();
    let index = crate::artifacts::text::SourceIndex::default();
    let occurrences: Vec<_> = findings
        .iter()
        .enumerate()
        .map(|(i, finding)| {
            let identity = fingerprint(document, finding);
            let counts = identity
                .evidence
                .iter()
                .map(|e| index.occurrences(document.source(), &e.context))
                .collect();
            let mut item = occurrence(
                identity,
                format!("{snapshot}:{i}"),
                finding.message.clone(),
                counts,
            );
            item.evaluation.semantics = semantics.into();
            item.positions = source_operands(finding).0;
            item
        })
        .collect();
    Revision {
        document: DocumentId {
            namespace: "path".into(),
            id: path.into(),
        },
        snapshot: snapshot.clone(),
        representation: snapshot,
        evaluations: occurrences.iter().map(|o| o.evaluation.clone()).collect(),
        occurrences,
        failures: Vec::new(),
    }
}

fn rule_identity(
    artifact: &crate::execution::run_results::ArtifactReport,
    rule: &crate::rule_id::RuleId,
) -> Result<String, String> {
    artifact
        .occurrence_identities
        .get(rule)
        .or_else(|| artifact.evaluation_identities().get(rule))
        .cloned()
        .ok_or_else(|| format!("{rule} has no evaluation identity; was it selected?"))
}

fn report_occurrence(
    artifact: &crate::execution::run_results::ArtifactReport,
    finding: &crate::execution::run_results::Diagnostic,
    id: String,
) -> Result<Occurrence, String> {
    let identity = diagnostic_fingerprint(finding)?;
    let counts = finding
        .identifying_fragments()
        .iter()
        .map(|f| f.context_occurrences)
        .collect();
    let mut item = occurrence(identity, id, finding.message.clone(), counts);
    item.evaluation.absence_complete = artifact.covers_absence(finding.rule_id.as_str());
    item.evaluation.complete = artifact.completed().contains(&finding.rule_id);
    item.evaluation.semantics = rule_identity(artifact, &finding.rule_id)?;
    if artifact
        .occurrence_identities
        .contains_key(&finding.rule_id)
    {
        for (anchor, fragment) in item.anchors.iter_mut().zip(finding.identifying_fragments()) {
            if fragment.span.start < artifact.body_start {
                anchor.story = "front-matter".into();
                // Narrowing the field selection can hide an unresolved finding.
                item.evaluation.absence_complete = false;
            }
        }
    }
    item.positions = finding
        .identifying_fragments()
        .iter()
        .map(|f| f.span.clone())
        .collect();
    Ok(item)
}

fn report_revision(
    artifact: &crate::execution::run_results::ArtifactReport,
    findings: &[crate::execution::run_results::Diagnostic],
    predecessor: Option<&Revision>,
) -> Result<Revision, String> {
    if let Some(revision) = &artifact.revision() {
        if revision.occurrences.len() != findings.len() {
            return Err("revision occurrence count differs from captured findings".into());
        }
        let mut revision = revision.clone();
        if artifact
            .selected()
            .iter()
            .any(|rule| !artifact.completed().contains(rule))
        {
            revision
                .failures
                .push("selected evaluation scopes are incomplete".into());
        }
        revision
            .failures
            .extend(artifact.failures().iter().map(|f| f.message.clone()));
        return Ok(revision);
    }
    if findings
        .iter()
        .flat_map(crate::execution::run_results::Diagnostic::fragments)
        .any(|fragment| {
            fragment.evidence.representation().kind()
                != crate::artifacts::evidence::RepresentationKind::Source
        })
    {
        return Err("derived evidence requires an explicit revision and coverage contract".into());
    }
    let snapshot = artifact
        .snapshot()
        .as_ref()
        .map_or("unreadable", |s| s.digest())
        .to_owned();
    let occurrences: Vec<_> = findings
        .iter()
        .enumerate()
        .map(|(i, finding)| report_occurrence(artifact, finding, format!("{snapshot}:{i}")))
        .collect::<Result<_, String>>()?;
    let representation =
        digest(&serde_json::to_vec(&artifact.inputs()).map_err(|e| e.to_string())?);
    let mut evaluations: Vec<_> = occurrences.iter().map(|o| o.evaluation.clone()).collect();
    for rule in artifact.selected() {
        let subcheck_prefix = check_identity(rule, Some(""));
        let prior_checks = predecessor.into_iter().flat_map(|prior| {
            prior.evaluations.iter().filter_map(|scope| {
                scope
                    .check
                    .starts_with(&subcheck_prefix)
                    .then_some(scope.check.clone())
            })
        });
        // Completing a rule covers its previously observed subchecks under the
        // same semantics; changed configuration still fails compatibility.
        for check in std::iter::once(check_identity(rule, None)).chain(prior_checks) {
            let mut scope = evaluation(check);
            scope.absence_complete = artifact.covers_absence(rule.as_str());
            scope.complete = artifact.completed().contains(rule);
            scope.semantics = rule_identity(artifact, rule)?;
            if !evaluations.contains(&scope) {
                evaluations.push(scope);
            }
        }
    }
    Ok(Revision {
        document: DocumentId {
            namespace: "path".into(),
            id: artifact.path().clone(),
        },
        snapshot: snapshot.clone(),
        representation: format!("{snapshot}:{representation}"),
        evaluations,
        occurrences,
        // Each selected rule has its own completion flag above. Only failures
        // outside those scopes invalidate the entire source revision.
        failures: artifact
            .failures()
            .iter()
            .filter(|failure| {
                failure
                    .rule_id()
                    .is_none_or(|id| !artifact.selected().contains(id))
            })
            .map(|f| f.message.clone())
            .collect(),
    })
}

/// Stable hex digest of a finding's baseline identity (rule, check, and
/// normalized source evidence), for carrying into SARIF `partialFingerprints`.
///
/// This is a candidate-evidence digest, not authorization to transfer acceptance.
/// Baselines also check duplicate counts, evaluation compatibility, and coverage.
/// Absolute line numbers and message wording do not participate.
#[must_use]
pub fn fingerprint_digest(document: &(impl TextSource + ?Sized), finding: &Finding) -> String {
    // Serialization of the inspectable identity is canonical: the struct's field
    // order is fixed and evidence preserves source order, so equal identities
    // digest equally.
    let identity = fingerprint(document, finding);
    let canonical = serde_json::to_vec(&identity).unwrap_or_default();
    digest(&canonical)
}

fn digest(canonical: &[u8]) -> String {
    Sha256::digest(canonical)
        .iter()
        .fold(String::with_capacity(64), |mut output, byte| {
            use std::fmt::Write as _;
            let _ = write!(output, "{byte:02x}");
            output
        })
}

/// Digest of captured evidence using the same identity as baseline matching.
///
/// # Errors
/// Returns an error when original evidence is missing or inconsistent.
pub fn diagnostic_digest(
    finding: &crate::execution::run_results::Diagnostic,
) -> Result<String, String> {
    let identity = diagnostic_fingerprint(finding)?;
    let canonical = serde_json::to_vec(&identity).map_err(|error| error.to_string())?;
    Ok(digest(&canonical))
}

fn diagnostic_fingerprint(
    finding: &crate::execution::run_results::Diagnostic,
) -> Result<Fingerprint, String> {
    let mut fragments = Vec::new();
    for fragment in finding.identifying_fragments() {
        let span = &fragment.context_span;
        if fragment.context.get(span.clone()) != Some(fragment.excerpt.as_str()) {
            return Err(format!(
                "{}: invalid baseline evidence context",
                finding.rule_id
            ));
        }
        let normalize = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
        fragments.push(Evidence {
            source: fragment.source.clone(),
            context: normalize(if finding.whole_file {
                &finding.message
            } else {
                &fragment.context
            }),
            start: normalize(&fragment.context[..span.start]).len(),
            end: normalize(&fragment.context[..span.end]).len(),
        });
    }
    let cross_artifact = finding
        .related
        .iter()
        .filter_map(|location| match location {
            crate::execution::RelatedLocation::CrossArtifact { artifact, anchor } => {
                Some(cross_artifact_identity(artifact, anchor.as_ref()))
            }
            _ => None,
        })
        .collect();
    Ok(Fingerprint {
        rule: finding.rule_id.to_string(),
        check: finding.finding_code.clone(),
        evidence: fragments,
        cross_artifact,
    })
}

fn source_operands(finding: &Finding) -> (Vec<Range<usize>>, Vec<String>) {
    let mut spans: Vec<_> = finding.frequency.as_ref().map_or_else(
        || vec![finding.span.clone()],
        |frequency| {
            frequency
                .occurrences
                .iter()
                .flat_map(|item| item.spans.clone())
                .collect()
        },
    );
    let mut cross_artifact = Vec::new();
    for location in &finding.related {
        match location {
            crate::execution::RelatedLocation::SameArtifact(span)
            | crate::execution::RelatedLocation::Structured { span, .. } => {
                spans.push(span.clone());
            }
            crate::execution::RelatedLocation::CrossArtifact { artifact, anchor } => {
                cross_artifact.push(cross_artifact_identity(artifact, anchor.as_ref()));
            }
            // A verdict's cited web sources are provenance, not identity: they
            // drift as the web changes, so they stay out of the fingerprint to
            // keep a claim's baseline stable across re-checks (ADR 0023).
            crate::execution::RelatedLocation::ExternalCitation { .. } => {}
        }
    }
    (spans, cross_artifact)
}

fn fingerprint(document: &(impl TextSource + ?Sized), finding: &Finding) -> Fingerprint {
    let (spans, cross_artifact) = source_operands(finding);
    Fingerprint {
        rule: finding.rule_id.to_string(),
        check: finding.finding_code.as_deref().map(str::to_owned),
        evidence: spans
            .into_iter()
            .map(|span| evidence(document.source(), span))
            .collect(),
        cross_artifact,
    }
}

/// Stable identity string for a cross-artifact related location. The revision is
/// part of the identity, so a finding that points at a different artifact
/// revision does not match a prior baseline entry.
fn cross_artifact_identity(
    artifact: &crate::artifacts::evidence::ArtifactRef,
    anchor: Option<&Range<usize>>,
) -> String {
    let anchor = anchor.map_or_else(String::new, |span| format!("#{}..{}", span.start, span.end));
    format!(
        "{}:{}@{}{anchor}",
        artifact.project, artifact.path, artifact.revision
    )
}

fn evidence(source: &str, span: Range<usize>) -> Evidence {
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
    let normalize = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    Evidence {
        source: "primary".into(),
        context: normalize(&source[start..end]),
        start: normalize(&source[start..span.start]).len(),
        end: normalize(&source[start..span.end]).len(),
    }
}
