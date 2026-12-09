//! Library-owned whole-run results shared by native checks and worker adapters.
// Cargo-pup 0.1.9 allowlists require ungrouped imports.

use crate::artifacts::evidence::Evidence;
use crate::artifacts::evidence::Snapshot;
use crate::execution::results::order_findings;
use crate::finding_management::run_gate;
use serde::Serialize;

/// Whether selected work finished, was only planned, or has gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Completion {
    /// Every selected check completed.
    Complete,
    /// Some requested work was planned instead of evaluated.
    Planned,
    /// At least one input or check failed or was cancelled.
    Partial,
}
/// Host policy outcome, independent of reporter output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// Complete evaluation with no findings.
    Clean,
    /// Complete evaluation with findings.
    Findings,
    /// Execution failed or was cancelled.
    Error,
    /// Planning cannot establish a clean result.
    NotEvaluated,
}
/// A representation fragment with independently typed original navigation.
#[derive(Clone, Debug, Serialize)]
pub struct Fragment {
    /// Original source path; absent for primary prose evidence.
    pub path: Option<String>,
    /// Named source role.
    pub source: String,
    /// Typed evidence anchored to the immutable original snapshot.
    pub evidence: Evidence,
    /// Logical address when this evidence identifies a structured scalar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structured: Option<crate::artifacts::structured::RecordLocation>,
    /// Exact representation text, including source spellings for source adapters.
    pub excerpt: String,
    /// Representation context; default source baselines use it for comparison.
    pub context: String,
    /// Exact context occurrences in the captured source; zero means unknown.
    pub context_occurrences: usize,
    /// Finding range relative to the retained context.
    pub context_span: std::ops::Range<usize>,
    /// Half-open representation UTF-8 range; original coordinates live in evidence.
    pub span: std::ops::Range<usize>,
    /// One-based representation line, not an original binary-document line.
    pub line: usize,
    /// One-based UTF-8 byte column.
    pub column: usize,
}
/// Aggregate measurements; supporting original spans live in the diagnostic fragments.
#[derive(Clone, Debug, Serialize)]
pub struct Frequency {
    /// Number of occurrences.
    pub count: usize,
    /// Decoded occurrence ranges and grouped supporting spans, when supplied by the evaluator.
    pub occurrences: Option<Vec<crate::artifacts::prose::Occurrence>>,
    /// Eligible word count.
    pub words: usize,
    /// Unrounded normalized rate.
    pub rate: f64,
    /// Number of words used to normalize the rate.
    pub per: f64,
    /// Maximum allowed normalized rate.
    pub maximum: f64,
    /// Whether a nonempty denominator produces a rate above the maximum.
    pub exceeded: bool,
}

/// Execution attribution, excluded from rule and baseline identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "runner", rename_all = "snake_case")]
pub enum Producer {
    /// Built-in lint entry points and their image checks.
    Builtin,
    /// Native check context or semantic capture.
    Native,
    /// Manifest-selected worker check.
    Worker {
        /// Validated plugin identity from the loaded manifest.
        name: String,
        /// Pinned implementation version from the loaded manifest.
        version: String,
    },
    /// SDK callback run.
    Sdk,
    /// Browser binding run.
    Browser,
}

impl Producer {
    /// Stable display name of the execution path.
    #[must_use]
    pub const fn runner(&self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Native => "native",
            Self::Worker { .. } => "worker",
            Self::Sdk => "sdk",
            Self::Browser => "browser",
        }
    }
}

/// Owned diagnostic; the first fragment is primary and the rest related.
#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    /// Execution path that produced this finding.
    pub producer: Producer,
    /// Qualified owner/rule identity.
    pub rule_id: String,
    /// Stable detector identity within the rule, when supplied.
    pub check_id: Option<String>,
    /// Effective policy severity, defaulting to error for worker checks.
    pub severity: crate::severity::Severity,
    /// Producer confidence; absent for deterministic checks.
    pub confidence: Option<f64>,
    /// Whether the supplied baseline accepted this occurrence.
    pub accepted: bool,
    /// Confidence policy excludes this finding from gating, without deleting it.
    pub low_confidence: bool,
    /// Format-specific provenance for this finding, such as an extracted image's parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<serde_json::Value>,
    /// Related evidence that is not a local source fragment.
    pub related: Vec<crate::execution::RelatedLocation>,
    /// Aggregate measurements, if this is a frequency finding.
    pub frequency: Option<Frequency>,
    /// Human-readable explanation.
    pub message: String,
    /// Nonempty, host-validated original fragments. These are not edit ranges.
    pub fragments: Vec<Fragment>,
    /// Optional machine-applicable remedy, with edits remapped to original source
    /// spans (ADR 0019). Absent when the rule declared none or its edits could not
    /// be mapped to contiguous source. These are the edit ranges, not `fragments`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<crate::execution::fix::Fix>,
}
impl Diagnostic {
    /// Whether this unaccepted finding blocks an evaluated run under its resolved policy.
    #[must_use]
    pub fn gates(&self) -> bool {
        !self.accepted && !self.low_confidence && self.severity == crate::severity::Severity::Error
    }
}
/// Failed or cancelled work, separate from policy findings.
#[derive(Clone, Debug, Serialize)]
pub struct Failure {
    /// Qualified extension identity, or input/adapter for preparation failures.
    pub extension: String,
    /// Actionable failure detail.
    pub message: String,
}
/// One declared input and its capture outcome, including clean evaluations.
#[derive(Clone, Debug, Serialize)]
pub struct InputSource {
    /// Requested scope and extraction attribution, including zero-finding checks.
    /// Contains identities and coverage metadata, never full extracted payloads.
    pub evaluation: Option<serde_json::Value>,
    /// Policy source role.
    pub source: String,
    /// Resolved original file locator.
    pub path: String,
    /// Exact captured byte identity, absent when capture failed.
    pub snapshot: Option<Snapshot>,
    /// Capture error; never treated as an empty input.
    pub error: Option<String>,
}
/// Input-qualified uncertainty or failure retained beside valid findings.
#[derive(Clone, Debug, Serialize)]
pub struct TargetOutcome {
    /// Qualified rule identifier.
    pub rule: String,
    /// Rule-local named input.
    pub input: String,
    /// Registered target or attempted dependency.
    pub target: String,
    /// Failed extraction or inconclusive evaluation.
    pub status: String,
    /// Explanation supplied by the host or worker.
    pub reason: String,
}
/// Captured results for one artifact, retaining identity even when checks fail.
#[derive(Clone, Debug, Serialize)]
pub struct ArtifactReport {
    /// Input path as supplied by the host.
    path: String,
    /// Effective policy for the original artifact scope.
    #[serde(skip)]
    finding_policy: crate::finding_management::FindingPolicy,
    /// Explicit revision contract for derived inputs or caller-owned identity.
    revision: Option<crate::artifacts::revisions::Revision>,
    /// Rule implementation/configuration revision supplied by the host.
    semantics: String,
    /// Correspondence decisions, preserving ambiguity and previous occurrences.
    comparison: Option<crate::artifacts::revisions::Comparison>,
    /// Original byte identity; absent for unreadable inputs and planning.
    snapshot: Option<Snapshot>,
    /// Explicit effective rule selection.
    selected: Vec<String>,
    /// Declared fact inputs by rule and input name; absent before input planning.
    inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    /// Rules that completed successfully, including clean checks.
    completed: Vec<String>,
    /// Valid findings retained from independently completed checks.
    findings: Vec<Diagnostic>,
    /// Failed checks or input preparation.
    failures: Vec<Failure>,
    /// Target-level failures and policy uncertainty.
    outcomes: Vec<TargetOutcome>,
    /// Attributed built-in failures, retained independently of display messages.
    execution_errors: Vec<super::ExecutionError>,
    /// Ephemeral claim overlays are available to in-process consumers.
    #[serde(skip)]
    claim_analyses: Vec<crate::claims::ClaimAnalysis>,
}
/// Versioned whole-run reporter input, assembled before any rendering.
///
/// Finalized policy cannot be overwritten by callers.
/// ```compile_fail
/// use omnicaliber_core::execution::run_results::{Gate, RunReport};
/// let mut report = RunReport::new(vec![], false);
/// report.gate = Gate::Error;
/// ```
/// Captured findings are exposed only through immutable references.
/// ```compile_fail
/// use omnicaliber_core::execution::run_results::RunReport;
/// fn erase_findings(report: &mut RunReport) {
///     report.artifacts()[0].findings().clear();
/// }
/// ```
#[derive(Clone, Debug, Serialize)]
pub struct RunReport {
    /// Library report schema version, independent of worker protocol versions.
    version: u32,
    /// Per-artifact identity, findings, failures, and coverage.
    artifacts: Vec<ArtifactReport>,
    /// Execution completion state.
    completion: Completion,
    /// Gate computed by the host, never by a reporter.
    gate: Gate,
    /// Whether any requested work was planned rather than evaluated.
    planned: bool,
    /// Format-specific capture provenance, independent of findings and completion.
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<serde_json::Value>,
}
impl RunReport {
    /// Order artifact records for deterministic machine output without changing their policy.
    pub fn sort_artifacts_by_path(&mut self) {
        self.artifacts
            .sort_by(|left, right| left.path.cmp(&right.path));
    }

    /// CLI status: planning returns zero but has a distinct, unevaluated gate.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self.gate {
            Gate::Clean | Gate::NotEvaluated => 0,
            Gate::Findings => 1,
            Gate::Error => 2,
        }
    }
}

impl ArtifactReport {
    pub(crate) fn finding_policy(&self) -> &crate::finding_management::FindingPolicy {
        &self.finding_policy
    }
    /// Attributed execution failures, including request origin and local stage.
    #[must_use]
    pub fn execution_errors(&self) -> &[super::ExecutionError] {
        &self.execution_errors
    }
    /// Claim captures retain their analysis identity and source evidence.
    #[must_use]
    pub fn claim_analyses(&self) -> &[crate::claims::ClaimAnalysis] {
        &self.claim_analyses
    }
    /// Read the captured path.
    #[must_use]
    pub fn path(&self) -> &String {
        &self.path
    }
    /// Read the captured revision.
    #[must_use]
    pub fn revision(&self) -> &Option<crate::artifacts::revisions::Revision> {
        &self.revision
    }
    /// Read the captured semantics.
    #[must_use]
    pub fn semantics(&self) -> &String {
        &self.semantics
    }
    /// Read the captured comparison.
    #[must_use]
    pub fn comparison(&self) -> &Option<crate::artifacts::revisions::Comparison> {
        &self.comparison
    }
    /// Read the captured snapshot.
    #[must_use]
    pub fn snapshot(&self) -> &Option<Snapshot> {
        &self.snapshot
    }
    /// Read the selected rule identities.
    #[must_use]
    pub fn selected(&self) -> &[String] {
        &self.selected
    }
    /// Read the captured inputs.
    #[must_use]
    pub fn inputs(
        &self,
    ) -> &std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>> {
        &self.inputs
    }
    /// Read the successfully completed rule identities.
    #[must_use]
    pub fn completed(&self) -> &[String] {
        &self.completed
    }
    /// Read the captured findings.
    #[must_use]
    pub fn findings(&self) -> &[Diagnostic] {
        &self.findings
    }
    /// Read the captured failures.
    #[must_use]
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }
    /// Read the captured outcomes.
    #[must_use]
    pub fn outcomes(&self) -> &[TargetOutcome] {
        &self.outcomes
    }
}

impl RunReport {
    /// Assemble immutable artifacts and derive execution and policy state.
    #[must_use]
    pub fn new(artifacts: Vec<ArtifactReport>, planning: bool) -> Self {
        let completion = if artifacts.iter().any(ArtifactReport::has_failures) {
            Completion::Partial
        } else if planning {
            Completion::Planned
        } else if artifacts.iter().any(|a| !a.is_complete()) {
            Completion::Partial
        } else {
            Completion::Complete
        };
        let gate = run_gate(completion, &artifacts);
        Self {
            version: 2,
            artifacts,
            completion,
            gate,
            planned: planning,
            details: None,
        }
    }
    /// Retain capture provenance without changing execution state.
    pub fn set_details(&mut self, details: serde_json::Value) {
        self.details = Some(details);
    }
    /// Read format-specific capture provenance.
    #[must_use]
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.details.as_ref()
    }
    /// Planning remains visible even when failures make completion partial.
    #[must_use]
    pub fn planned(&self) -> bool {
        self.planned
    }
    /// Mark a host-requested estimate, including runs with only local checks.
    pub fn mark_planned(&mut self) {
        self.planned = true;
        for artifact in &mut self.artifacts {
            artifact.completed.clear();
            artifact.comparison = None;
            for finding in &mut artifact.findings {
                finding.accepted = false;
            }
        }
        if self.completion != Completion::Partial {
            self.completion = Completion::Planned;
        }
        self.gate = run_gate(self.completion, &self.artifacts);
    }
    /// Combine captured artifacts without changing their evidence or losing planning state.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.artifacts.extend(other.artifacts);
        let mut result = Self::new(self.artifacts, self.planned || other.planned);
        result.details = match (self.details, other.details) {
            (None, details) | (details, None) => details,
            (Some(left), Some(right)) => Some(serde_json::json!({"runs": [left, right]})),
        };
        result
    }
    /// Set host identity before baseline matching or rendering.
    pub fn identify(&mut self, path: &str, semantics: &str) {
        for artifact in &mut self.artifacts {
            if artifact.path != path || artifact.semantics != semantics {
                artifact.comparison = None;
                artifact.revision = None;
                for finding in &mut artifact.findings {
                    finding.accepted = false;
                }
            }
            artifact.path = path.into();
            artifact.semantics = semantics.into();
        }
        self.gate = run_gate(self.completion, &self.artifacts);
    }
    /// Attribute captured findings to the binding that executed the run.
    pub fn set_producer(&mut self, producer: &Producer) {
        for artifact in &mut self.artifacts {
            for finding in &mut artifact.findings {
                finding.producer = producer.clone();
            }
        }
    }
    /// Apply effective severity and confidence policy without deleting diagnostics.
    pub fn apply_policy(&mut self, policy: &crate::finding_management::FindingPolicy) {
        for artifact in &mut self.artifacts {
            artifact.finding_policy = policy.clone();
            for finding in &mut artifact.findings {
                finding.severity = artifact.finding_policy.severity(&finding.rule_id);
                finding.low_confidence = artifact
                    .finding_policy
                    .is_low_confidence(&finding.rule_id, finding.confidence);
            }
        }
        self.gate = run_gate(self.completion, &self.artifacts);
    }
    /// Retain a host failure without losing captured results or planning state.
    pub fn fail(&mut self, failure: Failure) {
        if let Some(artifact) = self.artifacts.first_mut() {
            artifact.completed.retain(|id| id != &failure.extension);
            artifact.comparison = None;
            for finding in &mut artifact.findings {
                finding.accepted = false;
            }
            artifact.failures.push(failure);
        } else {
            let mut artifact = ArtifactAccumulator::new("<input>".into(), "host".into(), vec![]);
            artifact.fail(failure);
            self.artifacts.push(artifact.finish());
        }
        self.completion = Completion::Partial;
        self.gate = Gate::Error;
    }
    /// Read the report schema version.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }
    /// Read the captured artifacts.
    #[must_use]
    pub fn artifacts(&self) -> &[ArtifactReport] {
        &self.artifacts
    }
    /// Read execution completion independently of finding policy.
    #[must_use]
    pub fn completion(&self) -> Completion {
        self.completion
    }
    /// Read the current finding policy result.
    #[must_use]
    pub fn gate(&self) -> Gate {
        self.gate
    }
    /// Consume the run to retain its immutable artifact results.
    #[must_use]
    pub fn into_artifacts(self) -> Vec<ArtifactReport> {
        self.artifacts
    }
    /// Normalize host paths before baseline correspondence, clearing prior acceptance.
    /// # Errors
    /// Leaves the report unchanged if any path cannot be normalized.
    pub fn map_paths(
        &mut self,
        mut map: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<(), String> {
        let paths = self
            .artifacts
            .iter()
            .map(|artifact| map(&artifact.path))
            .collect::<Result<Vec<_>, _>>()?;
        for (artifact, path) in self.artifacts.iter_mut().zip(paths) {
            artifact.path = path;
            artifact.comparison = None;
            for finding in &mut artifact.findings {
                finding.accepted = false;
            }
        }
        self.gate = run_gate(self.completion, &self.artifacts);
        Ok(())
    }
    pub(crate) fn apply_comparisons(
        &mut self,
        comparisons: Vec<crate::artifacts::revisions::Comparison>,
    ) -> Result<(), String> {
        if comparisons.len() != self.artifacts.len()
            || self
                .artifacts
                .iter()
                .zip(&comparisons)
                .any(|(artifact, comparison)| artifact.findings.len() != comparison.matches.len())
        {
            return Err("baseline comparison does not cover captured findings".into());
        }
        for (artifact, mut comparison) in self.artifacts.iter_mut().zip(comparisons) {
            let complete = artifact.is_complete() && !self.planned;
            // Preserve correspondence evidence even when incomplete work forbids acceptance.
            for matched in &mut comparison.matches {
                matched.accepted &= complete;
            }
            for (finding, matched) in artifact.findings.iter_mut().zip(&comparison.matches) {
                finding.accepted = matched.accepted;
            }
            artifact.comparison = Some(comparison);
        }
        self.gate = run_gate(self.completion, &self.artifacts);
        Ok(())
    }
}
impl ArtifactReport {
    /// Whether every selected check succeeded without unresolved work.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.has_failures() && self.selected == self.completed
    }
    fn has_failures(&self) -> bool {
        !self.failures.is_empty()
            || !self.outcomes.is_empty()
            || self
                .inputs
                .values()
                .flat_map(|inputs| inputs.values())
                .any(|input| input.error.is_some())
    }
    /// Retain a host failure and invalidate completion for this artifact.
    #[must_use]
    pub fn with_failure(mut self, failure: Failure) -> Self {
        self.completed.retain(|id| id != &failure.extension);
        self.comparison = None;
        for finding in &mut self.findings {
            finding.accepted = false;
        }
        self.failures.push(failure);
        self
    }
}
/// Execution-owned mutable capture, consumed when its artifact is finalized.
pub struct ArtifactAccumulator {
    finding_policy: crate::finding_management::FindingPolicy,
    path: String,
    revision: Option<crate::artifacts::revisions::Revision>,
    semantics: String,
    snapshot: Option<Snapshot>,
    selected: Vec<String>,
    inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    findings: Vec<Diagnostic>,
    failures: Vec<Failure>,
    outcomes: Vec<TargetOutcome>,
    returned: std::collections::BTreeSet<String>,
    execution_errors: Vec<super::ExecutionError>,
    claim_analyses: Vec<crate::claims::ClaimAnalysis>,
}
impl ArtifactAccumulator {
    /// Select work before recording any check results.
    #[must_use]
    pub fn new(path: String, semantics: String, mut selected: Vec<String>) -> Self {
        selected.sort();
        let duplicate = selected.windows(2).any(|pair| pair[0] == pair[1]);
        selected.dedup();
        Self {
            finding_policy: crate::finding_management::FindingPolicy::default(),
            path,
            semantics,
            selected,
            returned: std::collections::BTreeSet::default(),
            execution_errors: Vec::new(),
            claim_analyses: Vec::new(),
            revision: None,
            snapshot: None,
            inputs: std::collections::BTreeMap::default(),
            findings: Vec::new(),
            failures: if duplicate {
                vec![Failure {
                    extension: "selection".into(),
                    message: "duplicate selected check".into(),
                }]
            } else {
                Vec::new()
            },
            outcomes: Vec::new(),
        }
    }
    /// Retain confidence thresholds for this artifact alongside resolved diagnostic severities.
    #[must_use]
    pub fn with_finding_policy(mut self, policy: crate::finding_management::FindingPolicy) -> Self {
        self.finding_policy = policy;
        self
    }
    pub(crate) fn with_evaluation_semantics(mut self, semantics: String) -> Self {
        self.semantics = semantics;
        self
    }
    pub(super) fn finding_policy(&self) -> &crate::finding_management::FindingPolicy {
        &self.finding_policy
    }

    /// Retain the byte identity captured before evaluation.
    pub fn capture_snapshot(&mut self, snapshot: Snapshot) {
        self.snapshot = Some(snapshot);
    }
    pub(super) fn extend_execution_errors(
        &mut self,
        errors: impl IntoIterator<Item = super::ExecutionError>,
    ) {
        self.execution_errors.extend(errors);
    }
    pub(super) fn extend_claim_analyses(
        &mut self,
        analyses: impl IntoIterator<Item = crate::claims::ClaimAnalysis>,
    ) {
        self.claim_analyses.extend(analyses);
    }
    pub(super) fn selected(&self) -> &[String] {
        &self.selected
    }
    /// Record a returned check, retaining findings even when capture failed.
    pub fn record(
        &mut self,
        id: &str,
        findings: impl IntoIterator<Item = Result<Diagnostic, String>>,
    ) {
        self.mark_returned(id);
        for finding in findings {
            match finding {
                Ok(finding) => self.push_finding(id, finding),
                Err(message) => self.fail(Failure {
                    extension: id.into(),
                    message,
                }),
            }
        }
    }
    pub(super) fn mark_returned(&mut self, id: &str) {
        if !self.selected.iter().any(|selected| selected == id) || !self.returned.insert(id.into())
        {
            self.fail(Failure {
                extension: id.into(),
                message: "unselected or duplicate check result".into(),
            });
        }
    }
    // Streamed native findings must pass the same validation as batched results.
    pub(super) fn push_finding(&mut self, id: &str, mut finding: Diagnostic) {
        if !self.selected.iter().any(|selected| selected == id) {
            self.fail(Failure {
                extension: id.into(),
                message: "unselected check finding".into(),
            });
        }
        if finding.rule_id != id {
            self.fail(Failure {
                extension: id.into(),
                message: "finding belongs to a different check".into(),
            });
        }
        finding.accepted = false;
        if let Some(severity) = self.finding_policy.declared_severity(&finding.rule_id) {
            finding.severity = severity;
        }
        self.findings.push(finding);
    }
    pub(super) fn capture_revision(&mut self, revision: crate::artifacts::revisions::Revision) {
        self.revision = Some(revision);
    }
    pub(super) fn set_dependencies(
        &mut self,
        semantics: String,
        inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
        outcomes: Vec<TargetOutcome>,
    ) {
        self.semantics = semantics;
        self.inputs = inputs;
        self.outcomes = outcomes;
    }
    pub(super) fn record_outcome(&mut self, outcome: TargetOutcome) {
        self.outcomes.push(outcome);
    }
    pub(super) fn path(&self) -> &str {
        &self.path
    }
    pub(super) fn semantics(&self) -> &str {
        &self.semantics
    }
    pub(super) fn inputs(
        &self,
    ) -> &std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>> {
        &self.inputs
    }
    pub(super) fn failures(&self) -> &[Failure] {
        &self.failures
    }
    pub(super) fn outcomes(&self) -> &[TargetOutcome] {
        &self.outcomes
    }
    /// Preserve an input, cancellation, or host failure.
    pub fn fail(&mut self, failure: Failure) {
        self.failures.push(failure);
    }
    pub(super) fn clear_completion(&mut self) {
        self.returned.clear();
    }
    /// Finalize completion only after all target outcomes have been captured.
    #[must_use]
    pub fn finish(mut self) -> ArtifactReport {
        for finding in &mut self.findings {
            finding.low_confidence = self
                .finding_policy
                .is_low_confidence(&finding.rule_id, finding.confidence);
        }
        let completed =
            self.selected
                .iter()
                .filter(|id| {
                    self.returned.contains(*id)
                        && !self
                            .failures
                            .iter()
                            .any(|failure| &failure.extension == *id)
                        && !self.outcomes.iter().any(|outcome| &outcome.rule == *id)
                        && !self.inputs.get(*id).is_some_and(|inputs| {
                            inputs.values().any(|input| input.error.is_some())
                        })
                })
                .cloned()
                .collect();
        order_findings(&mut self.findings);
        ArtifactReport {
            finding_policy: self.finding_policy,
            path: self.path,
            revision: self.revision,
            semantics: self.semantics,
            comparison: None,
            snapshot: self.snapshot,
            selected: self.selected,
            inputs: self.inputs,
            completed,
            findings: self.findings,
            failures: self.failures,
            outcomes: self.outcomes,
            execution_errors: self.execution_errors,
            claim_analyses: self.claim_analyses,
        }
    }
}
