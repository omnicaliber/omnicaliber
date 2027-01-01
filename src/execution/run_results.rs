//! Library-owned whole-run results shared by native checks and worker adapters.
// Cargo-pup 0.1.9 allowlists require ungrouped imports.

use crate::artifacts::evidence::ArtifactRef;
use crate::artifacts::evidence::Evidence;
use crate::artifacts::evidence::Snapshot;
use crate::execution::identity::Identities;
use crate::execution::results::order_findings;
use crate::finding_management::run_gate;
use crate::rule_id::RuleId;
use serde::Serialize;

/// One successful selector evaluation, before findings or model admission.
#[derive(Clone, Debug, Serialize)]
pub struct TargetSelection {
    /// Comparison that read this side, including its outcome across both sides.
    #[serde(skip)]
    pub comparison: Option<ComparisonSelection>,
    /// Rule that owns the selector.
    pub rule: RuleId,
    /// Option path within the rule.
    pub selector: String,
    /// Checkout path for a comparison side. Sentence counts belong to the artifact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Distinct names, matching sentences or selected action steps.
    pub selected: usize,
    /// Eligible sentences outside the filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<usize>,
    /// Sentences suppressed before filtering.
    pub suppressed: usize,
    /// Whether this selector needs a match.
    pub require_match: bool,
    /// Identity of the effective options, without their contents.
    pub configuration: String,
}

/// Evidence for grouping both selectors even when another comparison fails.
#[derive(Clone, Copy, Debug)]
pub struct ComparisonSelection {
    /// Position in the configured comparisons.
    pub index: usize,
    /// Both sides and the comparison finished without errors.
    pub completed: bool,
}

/// A failed selector can have a known zero count or no reliable count.
#[derive(Clone, Debug)]
pub enum SelectionFailure {
    /// A linked source failed. The diagnostic names the source and selector
    /// independently of the targets that depend on them.
    LinkedSource,
    /// The selector succeeded but needed at least one match.
    Empty(TargetSelection),
    /// A name comparison could not read a side completely.
    Unavailable {
        /// Position in the configured comparisons.
        index: usize,
        /// Identity of the effective comparison options.
        configuration: String,
        /// Option path of the failed side.
        selector: String,
        /// Input path or pattern.
        file: String,
    },
}

impl TargetSelection {
    /// Count an eligible sentence once even when several questions share it.
    #[must_use]
    pub fn sentences(
        rule: RuleId,
        configuration: String,
        scope: &crate::accounting::Selection,
        require_match: bool,
    ) -> Self {
        Self {
            rule,
            configuration,
            comparison: None,
            selector: "sentences".into(),
            file: None,
            selected: scope.selected,
            excluded: Some(scope.excluded),
            suppressed: scope.suppressed,
            require_match,
        }
    }
}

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
    /// Complete evaluation with no blocking findings. Warnings, low-confidence, and
    /// accepted findings can remain.
    Clean,
    /// Complete evaluation with at least one blocking finding.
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
///
/// Producers build one with [`Diagnostic::new`], which requires a primary
/// fragment, and may declare an initial severity with
/// [`Diagnostic::with_severity`]. Only finding management in this module sets
/// baseline acceptance, low-confidence status, and configured severity.
/// ```compile_fail,E0616
/// use omnicaliber_core::execution::run_results::Diagnostic;
/// fn accept(finding: &mut Diagnostic) {
///     finding.accepted = true;
/// }
/// ```
/// The fragment list cannot be emptied after construction.
/// ```compile_fail,E0616
/// use omnicaliber_core::execution::run_results::Diagnostic;
/// fn erase(finding: &mut Diagnostic) {
///     finding.fragments.clear();
/// }
/// ```
#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    /// Execution path that produced this finding.
    pub producer: Producer,
    /// Qualified owner/rule identity, first-party or supplied by a plugin or callback.
    pub rule_id: RuleId,
    /// Stable code for the kind of finding within the rule, when supplied.
    pub finding_code: Option<String>,
    /// Worker key for an independently checked file-set subject.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Configured reference type that matched this occurrence, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_type: Option<String>,
    /// Effective policy severity, defaulting to error for worker checks.
    severity: crate::severity::Severity,
    /// Producer confidence; absent for deterministic checks.
    pub confidence: Option<f64>,
    /// Whether the supplied baseline accepted this occurrence.
    accepted: bool,
    /// Confidence policy excludes this finding from gating, without deleting it.
    low_confidence: bool,
    /// Format-specific provenance for this finding, such as an extracted image's parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<serde_json::Value>,
    /// Derivations, in order, that produced the artifact this finding is on,
    /// such as `pdf-rendered-pages` (ADR 0056). Empty for a native view.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub derivations: Vec<String>,
    /// Related evidence that is not a local source fragment.
    pub related: Vec<crate::execution::RelatedLocation>,
    /// Aggregate measurements, if this is a frequency finding.
    pub frequency: Option<Frequency>,
    /// Human-readable explanation.
    pub message: String,
    /// Nonempty, host-validated original fragments. These are not edit ranges.
    fragments: Vec<Fragment>,
    /// Optional machine-applicable remedy, with edits remapped to original source
    /// spans (ADR 0019). Absent when the rule declared none or its edits could not
    /// be mapped to contiguous source. These are the edit ranges, not `fragments`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<crate::execution::fix::Fix>,
    #[serde(skip)]
    pending_deletion: Option<Box<PendingDeletion>>,
    #[serde(skip)]
    group: Option<GroupMembers>,
    /// No text shows this finding, so its message identifies it in a baseline.
    #[serde(skip)]
    pub(crate) whole_file: bool,
    /// How many leading fragments identify the finding in a baseline. Absent when all
    /// do. A finding over several files also has fragments that only explain it.
    #[serde(skip)]
    pub(crate) identifying: Option<usize>,
    /// Primary fragment indices where the prose view supplied a space.
    #[serde(skip)]
    pub(crate) prose_separators: Vec<usize>,
}
#[derive(Clone, Debug)]
struct PendingDeletion {
    fix: crate::execution::fix::Fix,
    unconfirmed: Vec<String>,
}

type GroupMembers = Vec<(String, Option<String>)>;

#[derive(Default)]
pub(super) struct ReportedGroups(std::collections::BTreeSet<GroupFinding>);

#[derive(Eq, PartialEq, Ord, PartialOrd)]
struct GroupFinding {
    members: GroupMembers,
    rule: RuleId,
    code: Option<String>,
    message: String,
    severity: crate::severity::Severity,
    accepted: bool,
}

impl ReportedGroups {
    pub(super) fn retain_first(&mut self, report: &mut RunReport) {
        for artifact in &mut report.artifacts {
            let mut visible = 0;
            artifact
                .grouped_anchors
                .extend(artifact.findings.extract_if(.., |finding| {
                    let Some(members) = finding.group.clone() else {
                        visible += 1;
                        return false;
                    };
                    let first = self.0.insert(GroupFinding {
                        members,
                        rule: finding.rule_id.clone(),
                        code: finding.finding_code.clone(),
                        message: finding.message.clone(),
                        severity: finding.severity,
                        accepted: finding.accepted,
                    });
                    if first {
                        visible += 1;
                    } else if let Some(comparison) = &mut artifact.comparison {
                        comparison.matches.remove(visible);
                    }
                    !first
                }));
        }
        report.gate = run_gate(report.completion, &report.artifacts);
    }
}

impl Diagnostic {
    pub(super) fn suppression_fix(
        &mut self,
        fix: crate::execution::fix::Fix,
        unconfirmed: Vec<String>,
    ) {
        if unconfirmed.is_empty() {
            self.fix = Some(fix);
        } else {
            self.pending_deletion = Some(Box::new(PendingDeletion { fix, unconfirmed }));
        }
    }

    /// Capture an unaccepted finding at error severity.
    ///
    /// The first fragment is primary and the rest are related. Producers
    /// collect fragments as a list, so emptiness is checked here rather than
    /// by a separate primary parameter.
    ///
    /// # Errors
    /// Returns an error when `fragments` is empty: a finding needs original evidence.
    pub fn new(
        producer: Producer,
        rule_id: RuleId,
        message: impl Into<String>,
        fragments: Vec<Fragment>,
    ) -> Result<Self, String> {
        if fragments.is_empty() {
            return Err(format!("{rule_id}: finding requires a primary fragment"));
        }
        Ok(Self {
            producer,
            rule_id,
            finding_code: None,
            subject: None,
            reference_type: None,
            whole_file: false,
            identifying: None,
            prose_separators: Vec::new(),
            severity: crate::severity::Severity::Error,
            confidence: None,
            accepted: false,
            low_confidence: false,
            origin: None,
            derivations: Vec::new(),
            related: Vec::new(),
            frequency: None,
            message: message.into(),
            fragments,
            fix: None,
            pending_deletion: None,
            group: None,
        })
    }
    /// Declare the producer's severity before recording; configured policy replaces it.
    #[must_use]
    pub fn with_severity(mut self, severity: crate::severity::Severity) -> Self {
        self.severity = severity;
        self
    }
    /// Effective severity: the producer's, then the configured policy's once applied.
    #[must_use]
    pub fn severity(&self) -> crate::severity::Severity {
        self.severity
    }
    /// Whether the supplied baseline accepted this occurrence.
    #[must_use]
    pub fn accepted(&self) -> bool {
        self.accepted
    }
    /// Whether confidence policy excludes this finding from gating.
    #[must_use]
    pub fn low_confidence(&self) -> bool {
        self.low_confidence
    }
    /// The fragment that locates the finding.
    #[must_use]
    pub fn primary(&self) -> &Fragment {
        &self.fragments[0]
    }
    /// The primary fragment followed by related fragments; never empty.
    #[must_use]
    pub fn fragments(&self) -> &[Fragment] {
        &self.fragments
    }
    /// The fragments that identify the finding in a baseline.
    pub(crate) fn identifying_fragments(&self) -> &[Fragment] {
        let count = self.identifying.unwrap_or(self.fragments.len());
        &self.fragments[..count.min(self.fragments.len())]
    }
    /// Edit fragments in place, such as remapping spans, without changing their number.
    pub fn fragments_mut(&mut self) -> &mut [Fragment] {
        &mut self.fragments
    }
    /// Whether this unaccepted finding blocks an evaluated run under its resolved policy.
    #[must_use]
    pub fn gates(&self) -> bool {
        !self.accepted && !self.low_confidence && self.severity == crate::severity::Severity::Error
    }
}
/// Failed or cancelled work, separate from policy findings.
#[derive(Clone, Debug, Serialize)]
pub struct Failure {
    /// Selector whose failure may recur on several inputs.
    #[serde(skip)]
    pub selection_failure: Option<Box<SelectionFailure>>,
    /// The check returned this error alongside its findings.
    #[serde(skip)]
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) returned: bool,
    /// The rule or host stage whose work failed.
    #[serde(rename = "extension")]
    pub subject: FailureSubject,
    /// Actionable failure detail.
    pub message: String,
    /// Failed work, or completed work that supports no conclusion.
    pub status: OutcomeStatus,
    /// Where in the artifact the work stopped, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<FailureLocation>,
    /// Measurements behind an inconclusive status, such as model scores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Other evidence a reader needs to settle the question.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<super::RelatedLocation>,
}
/// Original-source position of a failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FailureLocation {
    /// UTF-8 byte span.
    pub span: std::ops::Range<usize>,
    /// One-based line.
    pub line: usize,
    /// One-based byte column.
    pub column: usize,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)?;
        if let Some(detail) = &self.detail {
            write!(formatter, " ({detail})")?;
        }
        Ok(())
    }
}
impl Failure {
    /// Attribute a failure to one rule's evaluation.
    #[must_use]
    pub fn rule(id: RuleId, message: impl Into<String>) -> Self {
        Self::stage(FailureSubject::Rule(id), message)
    }
    /// Attribute a failure to a host stage rather than a rule.
    #[must_use]
    pub fn stage(subject: FailureSubject, message: impl Into<String>) -> Self {
        Self {
            subject,
            selection_failure: None,
            #[cfg(not(target_arch = "wasm32"))]
            returned: false,
            message: message.into(),
            status: OutcomeStatus::Failed,
            location: None,
            detail: None,
            related: Vec::new(),
        }
    }
    /// Keep the status and location of the evaluation that `error` stopped.
    /// A span outside `source` is dropped; the failure itself stays.
    #[must_use]
    pub(super) fn stopped_by(
        mut self,
        error: &super::ExecutionError,
        fragments: &super::capture::Fragments<'_>,
    ) -> Self {
        self.selection_failure.clone_from(&error.selection_failure);
        if let Some(stopped) = &error.stopped {
            self.status = stopped.status;
            self.detail.clone_from(&stopped.detail);
            self.related.clone_from(&stopped.related);
            self.location = fragments
                .capture(stopped.span.clone())
                .ok()
                .map(|fragment| FailureLocation {
                    span: fragment.span,
                    line: fragment.line,
                    column: fragment.column,
                });
        }
        self
    }
    /// Position for a diagnostic prefix: `path`, or `path:line:column`.
    #[must_use]
    pub fn anchor(&self, path: &str) -> String {
        self.location.as_ref().map_or_else(
            || path.to_owned(),
            |location| format!("{path}:{}:{}", location.line, location.column),
        )
    }
    /// Whether this failure leaves `rule` without a complete result.
    fn stops(&self, rule: &RuleId) -> bool {
        self.subject == FailureSubject::Suppressions || self.rule_id() == Some(rule)
    }
    /// Whether the check supplied this error alongside its findings.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub const fn returned_by_check(&self) -> bool {
        self.returned
    }
    /// The failed rule, when the failure belongs to one.
    #[must_use]
    pub fn rule_id(&self) -> Option<&RuleId> {
        match &self.subject {
            FailureSubject::Rule(id) => Some(id),
            _ => None,
        }
    }
}
/// What a [`Failure`] is attributed to: a selected rule or a host stage.
///
/// Serialized as one string. Rule identities always contain `/`, so they
/// never collide with the bare stage names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FailureSubject {
    /// A rule's evaluation, whether first-party or supplied by a plugin or callback.
    Rule(RuleId),
    /// Capturing or reading the artifact under evaluation.
    Input,
    /// Writing host output after evaluation.
    Output,
    /// Rule selection itself, such as a malformed or duplicate identity.
    Selection,
    /// Extracting code comments before rules evaluate them.
    Comments,
    /// Reading suppression comments. One with a mistake can hide any rule's
    /// findings, so this leaves every selected rule incomplete.
    Suppressions,
    /// Applying machine fixes.
    Fix,
    /// Reading or matching a baseline.
    Baseline,
}
impl FailureSubject {
    /// Serialized spelling: the rule identity or the stage name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Rule(id) => id.as_str(),
            Self::Input => "input",
            Self::Output => "output",
            Self::Selection => "selection",
            Self::Comments => "comments",
            Self::Suppressions => "suppressions",
            Self::Fix => "fix",
            Self::Baseline => "baseline",
        }
    }
}
impl std::fmt::Display for FailureSubject {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}
impl Serialize for FailureSubject {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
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
/// Why a target's evaluation did not reach a conclusion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    /// Preparing or extracting the target failed.
    Failed,
    /// The target was evaluated, but the evidence cannot settle the check.
    Inconclusive,
}
impl std::fmt::Display for OutcomeStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
        })
    }
}
/// Input-qualified uncertainty or failure retained beside valid findings.
#[derive(Clone, Debug, Serialize)]
pub struct TargetOutcome {
    /// Qualified rule identifier.
    pub rule: RuleId,
    /// Rule-local named input.
    pub input: String,
    /// Registered target or attempted dependency.
    pub target: String,
    /// Failed extraction or inconclusive evaluation.
    pub status: OutcomeStatus,
    /// Explanation supplied by the host or worker.
    pub reason: String,
}
/// Why part of an artifact's evaluation is incomplete, for text and notifications.
/// Rules that share a target, status, and reason share one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unresolved {
    /// Whether work failed or the evidence couldn't settle the check.
    pub status: OutcomeStatus,
    /// Affected rules, input, target, and reason, without the artifact's path.
    pub message: String,
}
/// A selected rule that the host left out because it can't check the artifact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkippedRule {
    /// Qualified rule identifier.
    pub rule: String,
    /// Why the rule can't check this artifact.
    pub reason: String,
}
/// Source text that rules left out because it may or may not be text for a reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnreadText {
    /// Where the text is.
    #[serde(flatten)]
    pub location: FailureLocation,
    /// Why the rules didn't read it.
    pub reason: String,
}
impl UnreadText {
    /// One line that places the text and says why it wasn't checked.
    #[must_use]
    pub fn describe(&self, path: &str) -> String {
        format!(
            "{path}:{}:{}: text not checked: {}",
            self.location.line, self.location.column, self.reason
        )
    }
}
/// Direct Markdown links from one complete inventory and source overlay.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LinkChecks {
    /// Project-relative paths queried for local links during dependency inspection.
    #[serde(skip)]
    pub lookups: std::collections::BTreeSet<String>,
    /// Project settings and roots used for extraction and lookup.
    pub configuration: String,
    /// Source identity in the inventory.
    pub from: ArtifactRef,
    /// Source bytes the extractor saw.
    pub snapshot: String,
    /// Number extracted before serialization, to detect incomplete lists.
    pub count: usize,
    /// Extracted links, including repeated destinations.
    pub occurrences: Vec<LinkCheck>,
}

/// One local destination and the resolver's answer, if queried.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LinkCheck {
    /// Range of the link syntax in the source.
    pub span: std::ops::Range<usize>,
    /// Destination after Markdown decoding.
    pub destination: String,
    /// Images and ordinary links have different directory policies.
    pub image: bool,
    /// Lookup result before finding suppression.
    pub outcome: LinkOutcome,
}

/// Evidence for comparing file links across inventories.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkOutcome {
    /// No file at the requested destination.
    Missing,
    /// The file lacked the requested fragment.
    MissingFragment,
    /// The resolver checked the file and any requested fragment.
    Verified(ArtifactRef),
    /// No unique file result available for comparison.
    Other,
}

/// Captured results for one artifact, retaining identity even when checks fail.
#[derive(Clone, Debug, Serialize)]
pub struct ArtifactReport {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    value_checks: Vec<super::linked_source::ValueCheck>,
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    document_reviews: Vec<crate::document_review::Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    partial_values: Option<String>,
    #[serde(skip)]
    has_directives: bool,
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip)]
    link_checks: Vec<LinkChecks>,
    /// Input path as supplied by the host.
    path: String,
    /// Effective policy for the original artifact scope.
    #[serde(skip)]
    finding_policy: crate::finding_management::FindingPolicy,
    /// Explicit revision contract for derived inputs or caller-owned identity.
    revision: Option<crate::artifacts::revisions::Revision>,
    /// What each selected rule's judgments depend on, for baseline matching.
    evaluation_identities: Identities,
    /// Meaning of a positive match when the selection only changes coverage.
    #[serde(skip)]
    pub(crate) occurrence_identities: Identities,
    #[serde(skip)]
    pub(crate) body_start: usize,
    /// Correspondence decisions, preserving ambiguity and previous occurrences.
    comparison: Option<crate::artifacts::revisions::Comparison>,
    /// Original byte identity; absent for unreadable inputs.
    snapshot: Option<Snapshot>,
    /// Explicit effective rule selection.
    selected: Vec<RuleId>,
    /// Targets each worker says it examined, keyed by rule.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    worker_targets: std::collections::BTreeMap<RuleId, u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    target_selections: Vec<TargetSelection>,
    #[serde(skip)]
    empty_targets: std::collections::BTreeMap<RuleId, &'static str>,
    /// Rules that the host left out because they can't check this artifact.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<SkippedRule>,
    /// Text that prose rules didn't check, in source order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unread: Vec<UnreadText>,
    /// Declared fact inputs by rule and input name; absent before input planning.
    inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    /// Rules that completed successfully, including clean checks.
    completed: Vec<RuleId>,
    /// Valid findings retained from independently completed checks.
    findings: Vec<Diagnostic>,
    // Baseline generation needs an anchor for each checked path, even when
    // another group member carries the visible diagnostic.
    #[serde(skip)]
    grouped_anchors: Vec<Diagnostic>,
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
/// How the command that made a run ended. The gate describes only the checks, so
/// a command can fail when its gate is clean.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommandReport {
    outcome: CommandOutcome,
    notifications: Vec<Notification>,
}
impl CommandReport {
    /// Whether the command did what it was asked to do.
    #[must_use]
    pub fn outcome(&self) -> CommandOutcome {
        self.outcome
    }
    /// Conditions that belong to the command instead of an artifact.
    #[must_use]
    pub fn notifications(&self) -> &[Notification] {
        &self.notifications
    }
}
/// Whether a command did what it was asked to do. Blocking findings are a success.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandOutcome {
    /// The gate and the notifications hold no error.
    Succeeded,
    /// The gate is an error, or a notification is.
    Failed,
}
/// A condition that belongs to the command instead of an artifact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notification {
    /// Whether the condition fails the command.
    pub level: NotificationLevel,
    /// What happened, in one line.
    pub message: String,
    /// What happened, for programs.
    #[serde(flatten)]
    pub condition: Condition,
}
/// Whether a notification fails the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLevel {
    /// The command can still succeed.
    Warning,
    /// The command failed.
    Error,
}
/// What a notification reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    /// An override's `files` pattern selected no file.
    UnmatchedOverride {
        /// Position in the configuration's `overrides` array, from zero.
        #[serde(rename = "override")]
        index: usize,
        /// Whether the override still applies through another pattern.
        applies: bool,
        /// The pattern as configured.
        pattern: String,
        /// Why the pattern selected nothing.
        reason: String,
    },
    /// No content rule applied to a file the caller named.
    NoApplicableRule {
        /// The artifact key in the report.
        path: String,
    },
    /// The CLI could not traverse part of a directory or glob.
    DiscoveryError,
    /// The run missed a coverage requirement.
    RuleCoverage {
        /// Qualified rule ID.
        rule: String,
        /// The coverage check that failed.
        requirement: &'static str,
    },
    /// Discovery skipped a symbolic link.
    SkippedSymlink {
        /// The link as encountered during traversal.
        path: String,
        /// Why the link was skipped.
        reason: String,
    },
    /// Two list entries differ only by leading `./` prefixes.
    RedundantPath {
        /// First spelling in the list.
        path: String,
        /// First different spelling of that path.
        alternate: String,
    },
    /// The user stopped the run.
    Interrupted,
    /// The run couldn't generate the baseline that was asked for.
    BaselineNotGenerated,
}
/// One rule that compared sets of files, over the whole run (ADR 0064).
#[derive(Clone, Debug, Serialize)]
pub struct FileSetRecord {
    /// Effective implementation and rule configuration.
    pub identity: String,
    /// Evidence returned by the comparison, absent when it did not return.
    pub comparison: Option<serde_json::Value>,
    /// Only errors returned by the worker. The public failures also include host errors.
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip)]
    pub(crate) comparison_errors: Vec<String>,
    /// Results the host could not publish.
    pub withheld: usize,
    /// Results suppressed by policy or comments.
    pub suppressed: usize,
    /// Targets the worker reports examining during comparison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_targets: Option<u32>,
    /// Qualified rule identifier.
    pub rule: RuleId,
    /// Members where the worker reports checking at least one target.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub examined_files: std::collections::BTreeSet<String>,
    /// Each set by its name in the rule's manifest.
    pub sets: std::collections::BTreeMap<String, FileSetMembers>,
    /// Why the rule has no complete result. A complete rule has none.
    pub failures: Vec<String>,
}
/// The files that the host found for one set.
#[derive(Clone, Debug, Serialize)]
pub struct FileSetMembers {
    /// The patterns that the configuration gives.
    pub files: Vec<String>,
    /// The patterns whose files the configuration leaves out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Whether the host found and read every file.
    pub complete: bool,
    /// Every file in path order.
    pub members: Vec<FileSetMember>,
    /// Paths that could lead to more files, and why the host couldn't look there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unlisted: Vec<FileSetMember>,
}
/// One path of a set and what the host learned about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileSetMember {
    /// Inputs and declarations for this collection.
    pub collection: Option<serde_json::Value>,
    /// Collection errors the harness can match before the report joins them for display.
    #[serde(skip)]
    pub(crate) collection_errors: Vec<String>,
    /// The path as the run's artifacts name their files.
    pub path: String,
    /// Exact captured byte identity, absent when the file wasn't read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    /// Why the set is incomplete without this path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
/// What the check established about an acceptance without a match.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaselineUsage {
    /// Compatible checks covered the occurrence and found no candidate.
    Unused,
    /// The check cannot establish absence.
    Unassessed,
}

/// A review item outside the current findings and gate.
#[derive(Clone, Debug, Serialize)]
pub struct BaselineNotice {
    /// Recording path.
    pub path: String,
    /// Qualified rule identifier.
    pub rule: String,
    /// ID in the baseline.
    pub occurrence: String,
    /// Recorded finding message.
    pub message: String,
    /// Whether the acceptance went unused.
    pub state: BaselineUsage,
    /// Evidence or gap behind this assessment.
    pub reason: &'static str,
}

impl BaselineNotice {
    /// Reason when the run contains no check of the recorded path.
    pub const UNCHECKED: &'static str = "path unchecked in this run";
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) baseline_usage: Option<Vec<BaselineNotice>>,
    /// Library report schema version, independent of worker protocol versions.
    version: u32,
    /// Per-artifact identity, findings, failures, and coverage.
    artifacts: Vec<ArtifactReport>,
    /// Rules that compared sets of files. Their findings are in the artifacts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    file_sets: Vec<FileSetRecord>,
    /// Execution completion state.
    completion: Completion,
    /// Gate computed by the host, never by a reporter.
    gate: Gate,
    /// Whether any requested work was planned rather than evaluated.
    planned: bool,
    /// How the command ended; absent when no command made the report.
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<CommandReport>,
    /// Format-specific capture provenance, independent of findings and completion.
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<serde_json::Value>,
}
impl RunReport {
    /// Accepted occurrences without a confirmed match in this check.
    #[must_use]
    pub fn baseline_usage(&self) -> Option<&[BaselineNotice]> {
        self.baseline_usage.as_deref()
    }

    /// Order artifact records for deterministic machine output without changing their policy.
    pub fn sort_artifacts_by_path(&mut self) {
        self.artifacts
            .sort_by(|left, right| left.path.cmp(&right.path));
    }

    /// CLI status: planning returns zero but has a distinct, unevaluated gate.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.command_failed() {
            return 2;
        }
        match self.gate {
            Gate::Clean | Gate::NotEvaluated => 0,
            Gate::Findings => 1,
            Gate::Error => 2,
        }
    }

    /// Record how the command ended. Call this last, because the outcome
    /// depends on the gate.
    pub fn set_command(&mut self, notifications: Vec<Notification>) {
        let failed = self.gate == Gate::Error
            || notifications
                .iter()
                .any(|notification| notification.level == NotificationLevel::Error);
        self.command = Some(CommandReport {
            outcome: if failed {
                CommandOutcome::Failed
            } else {
                CommandOutcome::Succeeded
            },
            notifications,
        });
    }

    /// Returns the command outcome and notifications when the CLI recorded them.
    /// SDK and watch reports can return `None`. A clean gate alone cannot
    /// tell you whether the command succeeded.
    #[must_use]
    pub fn command(&self) -> Option<&CommandReport> {
        self.command.as_ref()
    }

    /// Returns true only for a recorded command failure. Blocking findings
    /// alone return false, as does a report without a command. Use
    /// [`Self::command`] to distinguish success from absence.
    #[must_use]
    pub fn command_failed(&self) -> bool {
        self.command
            .as_ref()
            .is_some_and(|command| command.outcome == CommandOutcome::Failed)
    }
}

impl ArtifactReport {
    /// Inventory lookups retained for saved comparisons.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn link_checks(&self) -> &[LinkChecks] {
        &self.link_checks
    }

    /// An inline directive could hide evidence of a finding in this artifact.
    #[must_use]
    pub fn has_directives(&self) -> bool {
        self.has_directives
    }

    pub(crate) fn finding_policy(&self) -> &crate::finding_management::FindingPolicy {
        &self.finding_policy
    }
    /// Rules that the host left out because they can't check this artifact.
    #[must_use]
    pub fn skipped(&self) -> &[SkippedRule] {
        &self.skipped
    }
    /// Text that prose rules didn't check, in source order. It changes neither
    /// completion nor the gate, because it may not be prose at all.
    #[must_use]
    pub fn unread(&self) -> &[UnreadText] {
        &self.unread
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

    /// Reviews retain the approved passages and all selected claim outcomes.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn document_reviews(&self) -> &[crate::document_review::Report] {
        &self.document_reviews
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
    /// Read each selected rule's evaluation identity.
    #[must_use]
    pub fn evaluation_identities(&self) -> &Identities {
        &self.evaluation_identities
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
    /// Targets selected before admission, including those on incomplete checks.
    #[must_use]
    pub fn target_selections(&self) -> &[TargetSelection] {
        &self.target_selections
    }
    /// Why the rule ran without targets.
    #[must_use]
    pub fn empty_targets(&self, rule: &RuleId) -> Option<&'static str> {
        self.empty_targets.get(rule).copied()
    }

    /// How many targets the worker reports examining for this rule.
    #[must_use]
    pub fn worker_targets(&self, rule: &RuleId) -> Option<u32> {
        self.worker_targets.get(rule).copied()
    }

    /// Read the selected rule identities.
    #[must_use]
    pub fn selected(&self) -> &[RuleId] {
        &self.selected
    }
    /// Read the captured inputs.
    #[must_use]
    pub fn inputs(
        &self,
    ) -> &std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>> {
        &self.inputs
    }
    pub(crate) fn covers_absence(&self, rule: &str) -> bool {
        self.partial_values.as_deref() != Some(rule)
            && self.failures.iter().all(|failure| {
                failure
                    .rule_id()
                    .is_some_and(|other| other.as_str() != rule && self.selected.contains(other))
            })
    }

    /// Read the successfully completed rule identities.
    #[must_use]
    pub fn completed(&self) -> &[RuleId] {
        &self.completed
    }
    pub(crate) fn baseline_findings(&self) -> std::borrow::Cow<'_, [Diagnostic]> {
        if self.grouped_anchors.is_empty() {
            return std::borrow::Cow::Borrowed(&self.findings);
        }
        let mut findings = self.findings.clone();
        findings.extend_from_slice(&self.grouped_anchors);
        order_findings(&mut findings);
        std::borrow::Cow::Owned(findings)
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
    /// Incomplete work that [`failures`](Self::failures) doesn't list: target
    /// outcomes, then inputs that a rule declared but the host couldn't capture.
    #[must_use]
    pub fn unresolved(&self) -> Vec<Unresolved> {
        let mut groups: Vec<(&TargetOutcome, Vec<&str>)> = Vec::new();
        for outcome in &self.outcomes {
            match groups.iter_mut().find(|(known, _)| {
                known.status == outcome.status
                    && known.input == outcome.input
                    && known.target == outcome.target
                    && known.reason == outcome.reason
            }) {
                Some((_, rules)) if rules.contains(&outcome.rule.as_str()) => {}
                Some((_, rules)) => rules.push(outcome.rule.as_str()),
                None => groups.push((outcome, vec![outcome.rule.as_str()])),
            }
        }
        // A failed rule names the gaps that stopped it, so don't repeat those.
        let reported = |rule: &str, reason: &str| {
            self.failures
                .iter()
                .any(|failure| failure.subject.as_str() == rule && failure.message.contains(reason))
        };
        groups.retain_mut(|(outcome, rules)| {
            let gap = format!("{}: {}: {}", outcome.target, outcome.status, outcome.reason);
            rules.retain(|rule| !reported(rule, &gap));
            !rules.is_empty()
        });
        let outcomes = groups.into_iter().map(|(outcome, rules)| Unresolved {
            status: outcome.status,
            message: format!(
                "{}: {} {} {}: {}",
                rules.join(", "),
                outcome.status,
                outcome.input,
                outcome.target,
                outcome.reason
            ),
        });
        let inputs = self.inputs.iter().flat_map(|(rule, inputs)| {
            inputs.iter().filter_map(move |(name, input)| {
                let error = input.error.as_ref()?;
                if reported(rule, error) {
                    return None;
                }
                Some(Unresolved {
                    status: OutcomeStatus::Failed,
                    message: format!("{rule}: failed {name} {}: {error}", input.path),
                })
            })
        });
        let outcomes: Vec<_> = outcomes.collect();
        outcomes.into_iter().chain(inputs).collect()
    }
}

impl RunReport {
    /// Assemble immutable artifacts and derive execution and policy state.
    #[must_use]
    pub fn new(artifacts: Vec<ArtifactReport>, planning: bool) -> Self {
        Self::assemble(artifacts, Vec::new(), planning)
    }
    fn assemble(
        artifacts: Vec<ArtifactReport>,
        file_sets: Vec<FileSetRecord>,
        planning: bool,
    ) -> Self {
        let completion = if artifacts.iter().any(ArtifactReport::has_failures)
            || file_sets.iter().any(|record| !record.failures.is_empty())
        {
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
            baseline_usage: None,
            version: 4,
            artifacts,
            file_sets,
            completion,
            gate,
            planned: planning,
            command: None,
            details: None,
        }
    }
    /// The results of rules that compared sets of files, whose artifacts are merged
    /// separately. A failed one leaves the run partial.
    #[must_use]
    pub fn of_file_sets(file_sets: Vec<FileSetRecord>, planning: bool) -> Self {
        Self::assemble(Vec::new(), file_sets, planning)
    }
    /// Read the rules that compared sets of files.
    #[must_use]
    pub fn file_sets(&self) -> &[FileSetRecord] {
        &self.file_sets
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
    /// Fold another evaluation of the same inputs into this report, such as the
    /// source stage beside a format runner (ADR 0052). Artifacts with the same
    /// path become one artifact whose rule selection is the union of both; the
    /// others are kept as they are.
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        let planned = self.planned || other.planned;
        let details = self.details;
        let mut artifacts = self.artifacts;
        for incoming in other.artifacts {
            match artifacts
                .iter_mut()
                .find(|artifact| artifact.path == incoming.path)
            {
                Some(artifact) => artifact.absorb(incoming),
                None => artifacts.push(incoming),
            }
        }
        let mut file_sets = self.file_sets;
        file_sets.extend(other.file_sets);
        let mut result = Self::assemble(artifacts, file_sets, planned);
        result.details = details.or(other.details);
        result
    }
    /// Combine captured artifacts without changing their evidence or losing planning state.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self::merge_all([self, other])
    }
    /// [`Self::merge`] for any number of reports. Completion and the gate depend
    /// on every artifact, so merging a large run one file at a time is quadratic.
    #[must_use]
    pub fn merge_all(reports: impl IntoIterator<Item = Self>) -> Self {
        let mut artifacts = Vec::new();
        let mut file_sets = Vec::new();
        let mut planned = false;
        let mut combined = None;
        for report in reports {
            artifacts.extend(report.artifacts);
            file_sets.extend(report.file_sets);
            planned |= report.planned;
            combined = match (combined, report.details) {
                (None, details) | (details, None) => details,
                (Some(left), Some(right)) => Some(serde_json::json!({"runs": [left, right]})),
            };
        }
        let mut result = Self::assemble(artifacts, file_sets, planned);
        result.details = combined;
        result
    }
    /// A report in which each rule failed because the host can't run it. Combine
    /// it with the results of the rules that did run.
    #[must_use]
    pub fn not_run(path: &str, rules: impl IntoIterator<Item = RuleId>, reason: &str) -> Self {
        let rules: Vec<RuleId> = rules.into_iter().collect();
        if rules.is_empty() {
            return Self::new(Vec::new(), false);
        }
        let mut artifact = ArtifactAccumulator::new(path.into(), "unevaluated", rules.clone());
        for rule in rules {
            artifact.fail(Failure::rule(rule, reason));
        }
        Self::new(vec![artifact.finish()], false)
    }
    /// Record the rules that the host left out of the artifact at `path`. This
    /// changes neither completion nor the gate.
    pub fn record_skipped(&mut self, path: &str, skipped: impl IntoIterator<Item = SkippedRule>) {
        if let Some(artifact) = self
            .artifacts
            .iter_mut()
            .find(|artifact| artifact.path == path)
        {
            artifact.skipped.extend(skipped);
        }
    }
    /// Name the artifact before baseline matching or rendering.
    pub fn identify(&mut self, path: &str) {
        for artifact in &mut self.artifacts {
            if artifact.path != path {
                artifact.comparison = None;
                artifact.revision = None;
                for finding in &mut artifact.findings {
                    finding.accepted = false;
                }
            }
            artifact.path = path.into();
        }
        self.gate = run_gate(self.completion, &self.artifacts);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn select_prose_fields(
        &mut self,
        rule: &RuleId,
        selection: &serde_json::Value,
        local_body_start: Option<usize>,
    ) {
        for artifact in &mut self.artifacts {
            if let Some(identity) = artifact.evaluation_identities.get_mut(rule) {
                if let Some(start) = local_body_start {
                    artifact.body_start = start;
                    artifact
                        .occurrence_identities
                        .insert(rule.clone(), identity.clone());
                }
                *identity = crate::execution::identity::extend(identity, selection);
            }
        }
    }

    /// Add what an evaluation read beyond the rules' own definitions, such as
    /// extractor settings, to the identity of each rule it names.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn depend_on(
        &mut self,
        dependencies: &std::collections::BTreeMap<RuleId, serde_json::Value>,
    ) {
        for artifact in &mut self.artifacts {
            for (rule, identity) in artifact
                .evaluation_identities
                .iter_mut()
                .chain(&mut artifact.occurrence_identities)
            {
                if let Some(facts) = dependencies.get(rule) {
                    *identity = crate::execution::identity::extend(identity, facts);
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn record_links(&mut self, checks: LinkChecks) {
        if let [artifact] = self.artifacts.as_mut_slice() {
            artifact.link_checks.push(checks);
        }
    }
    /// Prefix every captured finding's derivations with the ones that produced
    /// its artifact; a finding over OCR text of an extracted image already
    /// records `image-ocr`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn record_derivations(&mut self, derivations: &[&str]) {
        for artifact in &mut self.artifacts {
            for finding in &mut artifact.findings {
                finding
                    .derivations
                    .splice(0..0, derivations.iter().map(|name| (*name).to_owned()));
            }
        }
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
    /// Sum sentence and action counts across artifacts with the same rule options.
    /// Both members can trigger the same comparison, so keep each side once.
    #[must_use]
    pub fn selection_totals(&self) -> Vec<TargetSelection> {
        Self::totals(std::slice::from_ref(self))
    }

    fn totals(reports: &[Self]) -> Vec<TargetSelection> {
        let mut totals = std::collections::BTreeMap::<_, TargetSelection>::new();
        for count in reports
            .iter()
            .flat_map(Self::artifacts)
            .flat_map(ArtifactReport::target_selections)
        {
            let key = (&count.rule, &count.configuration, &count.selector);
            let Some(total) = totals.get_mut(&key) else {
                totals.insert(key, count.clone());
                continue;
            };
            if let (Some(pair), Some(other)) = (&mut total.comparison, count.comparison) {
                pair.completed &= other.completed;
            }
            if let (Some(total_excluded), Some(excluded)) = (&mut total.excluded, count.excluded) {
                *total_excluded += excluded;
            }
            if count.comparison.is_none() {
                total.selected += count.selected;
                total.suppressed += count.suppressed;
            }
        }
        totals.into_values().collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pending_selector_requirement(&self) -> bool {
        self.artifacts
            .iter()
            .flat_map(ArtifactReport::target_selections)
            .any(|s| s.require_match && s.comparison.is_none() && s.selected == 0)
    }

    /// Enforce minimums across all inputs before matching baselines or rendering.
    pub fn enforce_selector_requirements(reports: &mut [Self]) {
        for total in Self::totals(reports) {
            if total.comparison.is_some() || !total.require_match || total.selected != 0 {
                continue;
            }
            let message = match total.excluded {
                Some(excluded) => format!(
                    "{} {}: require_match selected 0 sentences across the run ({excluded} excluded, configuration {:.12})",
                    total.rule, total.selector, total.configuration
                ),
                None => format!(
                    "{} {}: require_match selected 0 action steps across the run (configuration {:.12})",
                    total.rule, total.selector, total.configuration
                ),
            };
            for report in &mut *reports {
                for artifact in &mut report.artifacts {
                    if artifact.target_selections.iter().any(|s| {
                        s.rule == total.rule
                            && s.configuration == total.configuration
                            && s.selector == total.selector
                    }) {
                        artifact.record_failure(Failure {
                            selection_failure: Some(Box::new(SelectionFailure::Empty(
                                total.clone(),
                            ))),
                            ..Failure::rule(total.rule.clone(), message.clone())
                        });
                        report.completion = Completion::Partial;
                        report.gate = Gate::Error;
                    }
                }
            }
        }
    }

    /// Retain a host failure without losing captured results or planning state.
    pub fn fail(&mut self, failure: Failure) {
        if let Some(artifact) = self.artifacts.first_mut() {
            artifact.completed.retain(|id| !failure.stops(id));
            artifact.comparison = None;
            for finding in &mut artifact.findings {
                finding.accepted = false;
            }
            artifact.failures.push(failure);
        } else {
            let mut artifact = ArtifactAccumulator::new("<input>".into(), "host", vec![]);
            artifact.fail(failure);
            self.artifacts.push(artifact.finish());
        }
        self.completion = Completion::Partial;
        self.gate = Gate::Error;
    }
    /// Replace the failures whose message is one of `causes` with a single input
    /// failure. The rules that they name stay incomplete.
    pub(crate) fn fail_input_once(&mut self, message: &str, causes: &[&str]) {
        for artifact in &mut self.artifacts {
            let before = artifact.failures.len();
            artifact
                .failures
                .retain(|failure| !causes.contains(&failure.message.as_str()));
            if artifact.failures.len() < before {
                let failure = Failure::stage(FailureSubject::Input, message);
                artifact.failures.insert(0, failure);
            }
        }
    }
    /// Retain an extraction outcome on the first artifact. Like a failure, it
    /// leaves the run partial and the rule incomplete, but keeps its findings.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn record_outcome(&mut self, outcome: TargetOutcome) {
        if let Some(artifact) = self.artifacts.first_mut() {
            artifact.completed.retain(|id| *id != outcome.rule);
            artifact.comparison = None;
            for finding in &mut artifact.findings {
                finding.accepted = false;
            }
            artifact.outcomes.push(outcome);
        } else {
            let mut artifact = ArtifactAccumulator::new("<input>".into(), "host", vec![]);
            artifact.record_outcome(outcome);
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
                .any(|(artifact, comparison)| {
                    artifact.findings.len() + artifact.grouped_anchors.len()
                        != comparison.matches.len()
                })
        {
            return Err("baseline comparison does not cover captured findings".into());
        }
        for (artifact, mut comparison) in self.artifacts.iter_mut().zip(comparisons) {
            if !artifact.grouped_anchors.is_empty() {
                artifact.findings.append(&mut artifact.grouped_anchors);
                order_findings(&mut artifact.findings);
            }
            // The revision accounts for failures. Target outcomes and input
            // errors can block acceptance without appearing in that revision.
            let allow_acceptance = !self.planned && !artifact.has_unresolved_inputs();
            for (finding, matched) in artifact.findings.iter_mut().zip(&mut comparison.matches) {
                matched.accepted &= allow_acceptance;
                finding.accepted = matched.accepted;
            }
            artifact.comparison = Some(comparison);
        }
        // Applying a baseline to an existing run can split a group when
        // only some of its checked paths have accepted occurrences.
        ReportedGroups::default().retain_first(self);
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
        !self.failures.is_empty() || self.has_unresolved_inputs()
    }
    fn has_unresolved_inputs(&self) -> bool {
        !self.outcomes.is_empty()
            || self
                .inputs
                .values()
                .flat_map(|inputs| inputs.values())
                .any(|input| input.error.is_some())
    }
    // A directive can name rules from different stages. Require a forbidden
    // finding for every remaining name at this exact directive before deleting it.
    fn resolve_suppression_fixes(&mut self) {
        fn key<'a>(finding: &'a Diagnostic, rule: &'a str) -> (&'a str, usize, usize, &'a str) {
            let fragment = finding.primary();
            let snapshot = fragment.evidence.representation().original();
            (
                snapshot.digest(),
                fragment.span.start,
                fragment.span.end,
                rule,
            )
        }
        if !self
            .findings
            .iter()
            .any(|finding| finding.pending_deletion.is_some())
        {
            return;
        }
        let forbidden: std::collections::BTreeSet<_> = self
            .findings
            .iter()
            .filter(|finding| {
                matches!(finding.producer, Producer::Builtin)
                    && finding.rule_id == crate::finding_management::suppressions::FORBIDDEN
            })
            .filter_map(|finding| Some(key(finding, finding.finding_code.as_deref()?)))
            .collect();
        let resolved: Vec<_> = self
            .findings
            .iter()
            .enumerate()
            .filter_map(|(index, finding)| {
                let pending = finding.pending_deletion.as_ref()?;
                pending
                    .unconfirmed
                    .iter()
                    .all(|rule| forbidden.contains(&key(finding, rule)))
                    .then_some(index)
            })
            .collect();
        for index in resolved {
            let finding = &mut self.findings[index];
            finding.fix = finding.pending_deletion.take().map(|pending| pending.fix);
        }
    }

    fn absorb(&mut self, other: Self) {
        self.has_directives |= other.has_directives;
        #[cfg(not(target_arch = "wasm32"))]
        self.link_checks.extend(other.link_checks);
        self.evaluation_identities
            .extend(other.evaluation_identities);
        self.occurrence_identities
            .extend(other.occurrence_identities);
        self.body_start = self.body_start.max(other.body_start);
        self.snapshot = self.snapshot.take().or(other.snapshot);
        self.worker_targets.extend(other.worker_targets);
        self.target_selections.extend(other.target_selections);
        self.empty_targets.extend(other.empty_targets);
        self.selected.extend(other.selected);
        self.selected.sort();
        self.selected.dedup();
        self.completed.extend(other.completed);
        self.completed.sort();
        self.completed.dedup();
        self.skipped.extend(other.skipped);
        for unread in other.unread {
            if !self.unread.contains(&unread) {
                self.unread.push(unread);
            }
        }
        self.unread.sort_by_key(|unread| unread.location.span.start);
        self.inputs.extend(other.inputs);
        self.value_checks.extend(other.value_checks);
        #[cfg(not(target_arch = "wasm32"))]
        self.document_reviews.extend(other.document_reviews);
        self.partial_values = self.partial_values.take().or(other.partial_values);
        self.findings.extend(other.findings);
        self.resolve_suppression_fixes();
        order_findings(&mut self.findings);
        for failure in other.failures {
            // Two stages can read the same suppression comment.
            let repeated = failure.subject == FailureSubject::Suppressions
                && self.failures.iter().any(|known| {
                    known.subject == failure.subject
                        && known.message == failure.message
                        && known.location == failure.location
                });
            if !repeated {
                self.failures.push(failure);
            }
        }
        // Stages read different comments, so put the mistakes in source order.
        self.failures.sort_by_key(|failure| {
            let mistake = failure.subject == FailureSubject::Suppressions;
            let start = failure.location.as_ref().map(|at| at.span.start);
            (mistake, start.filter(|_| mistake))
        });
        // A rule that one stage ran and another couldn't isn't complete.
        let failures = &self.failures;
        self.completed
            .retain(|id| !failures.iter().any(|failure| failure.stops(id)));
        self.outcomes.extend(other.outcomes);
        for error in other.execution_errors {
            let mistake = |error: &super::ExecutionError| {
                error
                    .local
                    .as_ref()
                    .is_some_and(|local| local.stage == super::AnalysisStage::Suppressions)
            };
            let repeated = mistake(&error)
                && self.execution_errors.iter().any(|known| {
                    mistake(known)
                        && known.message == error.message
                        && known.stopped == error.stopped
                });
            if !repeated {
                self.execution_errors.push(error);
            }
        }
        self.claim_analyses.extend(other.claim_analyses);
    }
    /// Retain a host failure and invalidate completion for this artifact.
    #[must_use]
    pub fn with_failure(mut self, failure: Failure) -> Self {
        self.record_failure(failure);
        self
    }
    fn record_failure(&mut self, failure: Failure) {
        self.completed.retain(|id| !failure.stops(id));
        self.comparison = None;
        for finding in &mut self.findings {
            finding.accepted = false;
        }
        self.failures.push(failure);
    }
}
/// Execution-owned mutable capture, consumed when its artifact is finalized.
pub struct ArtifactAccumulator {
    pub(crate) has_directives: bool,
    finding_policy: crate::finding_management::FindingPolicy,
    path: String,
    revision: Option<crate::artifacts::revisions::Revision>,
    identities: Identities,
    snapshot: Option<Snapshot>,
    selected: Vec<RuleId>,
    pub(super) worker_targets: std::collections::BTreeMap<RuleId, u32>,
    target_selections: Vec<TargetSelection>,
    pub(super) empty_targets: std::collections::BTreeMap<RuleId, &'static str>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) document_reviews: Vec<crate::document_review::Report>,
    pub(super) value_checks: Vec<super::linked_source::ValueCheck>,
    pub(super) partial_values: Option<String>,
    inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    findings: Vec<Diagnostic>,
    failures: Vec<Failure>,
    outcomes: Vec<TargetOutcome>,
    returned: std::collections::BTreeSet<RuleId>,
    execution_errors: Vec<super::ExecutionError>,
    claim_analyses: Vec<crate::claims::ClaimAnalysis>,
    unread: Vec<UnreadText>,
}
impl ArtifactAccumulator {
    pub(super) fn group_findings(&mut self, rule: &str, path: &str) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut members: GroupMembers = self
            .inputs
            .get(rule)
            .into_iter()
            .flat_map(|inputs| inputs.values())
            .map(|input| {
                (
                    input.path.clone(),
                    input.snapshot.as_ref().map(|s| s.digest().to_owned()),
                )
            })
            .collect();
        members.push((path.to_owned(), Some(snapshot.digest().to_owned())));
        members.sort();
        for finding in &mut self.findings {
            if finding.rule_id.as_str() == rule {
                finding.group = Some(members.clone());
            }
        }
    }

    /// Select identities from configuration, a plugin registry, or a caller.
    ///
    /// A malformed identity cannot be selected as a rule, so it is recorded as a
    /// selection failure naming it and the artifact cannot complete.
    #[must_use]
    pub fn select<I: AsRef<str>>(
        path: String,
        semantics: &str,
        identities: impl IntoIterator<Item = I>,
    ) -> Self {
        let mut selected = Vec::new();
        let mut invalid = Vec::new();
        for identity in identities {
            match RuleId::new(identity) {
                Ok(id) => selected.push(id),
                Err(message) => invalid.push(message),
            }
        }
        let mut artifact = Self::new(path, semantics, selected);
        for message in invalid {
            artifact.fail(Failure::stage(FailureSubject::Selection, message));
        }
        artifact
    }
    /// Select work before recording any check results. `semantics` is the
    /// caller's revision of each selected rule's behavior.
    #[must_use]
    pub fn new(path: String, semantics: &str, mut selected: Vec<RuleId>) -> Self {
        selected.sort();
        let duplicate = selected.windows(2).any(|pair| pair[0] == pair[1]);
        selected.dedup();
        Self {
            has_directives: false,
            finding_policy: crate::finding_management::FindingPolicy::default(),
            path,
            identities: selected
                .iter()
                .map(|rule| (rule.clone(), semantics.to_owned()))
                .collect(),
            selected,
            worker_targets: std::collections::BTreeMap::new(),
            target_selections: Vec::new(),
            empty_targets: std::collections::BTreeMap::new(),
            returned: std::collections::BTreeSet::default(),
            execution_errors: Vec::new(),
            claim_analyses: Vec::new(),
            unread: Vec::new(),
            revision: None,
            snapshot: None,
            value_checks: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            document_reviews: Vec::new(),
            partial_values: None,
            inputs: std::collections::BTreeMap::default(),
            findings: Vec::new(),
            failures: if duplicate {
                vec![Failure::stage(
                    FailureSubject::Selection,
                    "duplicate selected check",
                )]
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
    /// Replace the identities of selected rules that `identities` names.
    #[must_use]
    pub fn with_identities(mut self, identities: Identities) -> Self {
        for (rule, identity) in identities {
            if let Some(known) = self.identities.get_mut(&rule) {
                *known = identity;
            }
        }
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
    pub(super) fn extend_selections(
        &mut self,
        selections: impl IntoIterator<Item = TargetSelection>,
    ) {
        self.target_selections.extend(selections);
    }
    pub(super) fn extend_claim_analyses(
        &mut self,
        analyses: impl IntoIterator<Item = crate::claims::ClaimAnalysis>,
    ) {
        self.claim_analyses.extend(analyses);
    }
    pub(super) fn extend_unread(&mut self, unread: impl IntoIterator<Item = UnreadText>) {
        // Rules that read the same text report the same gaps.
        for unread in unread {
            if !self.unread.contains(&unread) {
                self.unread.push(unread);
            }
        }
    }
    pub(super) fn selected(&self) -> &[RuleId] {
        &self.selected
    }
    /// A directive violation belongs to the engine even in a worker-only run.
    pub(super) fn select_suppression_policy(&mut self) -> RuleId {
        let id = RuleId::from_static(crate::finding_management::suppressions::FORBIDDEN);
        if let Err(index) = self.selected.binary_search(&id) {
            self.identities.insert(id.clone(), "1".into());
            self.selected.insert(index, id.clone());
        }
        id
    }

    /// Record a returned check, retaining findings even when capture failed.
    pub fn record(
        &mut self,
        id: &RuleId,
        findings: impl IntoIterator<Item = Result<Diagnostic, String>>,
    ) {
        self.mark_returned(id);
        for finding in findings {
            match finding {
                Ok(finding) => self.push_finding(id, finding),
                Err(message) => self.fail(Failure {
                    #[cfg(not(target_arch = "wasm32"))]
                    returned: true,
                    ..Failure::rule(id.clone(), message)
                }),
            }
        }
    }
    /// The failures of this rule so far.
    pub(super) fn failures_of(&self, id: &RuleId) -> impl Iterator<Item = &str> {
        self.failures
            .iter()
            .filter(move |failure| failure.rule_id() == Some(id))
            .map(|failure| failure.message.as_str())
    }
    /// Keep the findings of a check that didn't finish, so its rule stays incomplete.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn record_incomplete(
        &mut self,
        id: &RuleId,
        findings: impl IntoIterator<Item = Diagnostic>,
    ) {
        for finding in findings {
            self.push_finding(id, finding);
        }
    }
    pub(super) fn mark_returned(&mut self, id: &RuleId) {
        if !self.selected.contains(id) || !self.returned.insert(id.clone()) {
            self.fail(Failure::rule(
                id.clone(),
                "unselected or duplicate check result",
            ));
        }
    }
    // Streamed native findings must pass the same validation as batched results.
    pub(super) fn push_finding(&mut self, id: &RuleId, mut finding: Diagnostic) {
        if !self.selected.contains(id) {
            self.fail(Failure::rule(id.clone(), "unselected check finding"));
        }
        if &finding.rule_id != id {
            self.fail(Failure::rule(
                id.clone(),
                "finding belongs to a different check",
            ));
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
        inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
        outcomes: Vec<TargetOutcome>,
    ) {
        self.inputs = inputs;
        self.outcomes = outcomes;
    }
    pub(super) fn record_inputs(
        &mut self,
        inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    ) {
        self.inputs.extend(inputs);
    }
    pub(super) fn record_outcome(&mut self, outcome: TargetOutcome) {
        self.outcomes.push(outcome);
    }
    pub(super) fn path(&self) -> &str {
        &self.path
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
                        && !self.failures.iter().any(|failure| failure.stops(id))
                        && !self.outcomes.iter().any(|outcome| &outcome.rule == *id)
                        && !self.inputs.get(id.as_str()).is_some_and(|inputs| {
                            inputs.values().any(|input| input.error.is_some())
                        })
                })
                .cloned()
                .collect();
        order_findings(&mut self.findings);
        ArtifactReport {
            has_directives: self.has_directives,
            #[cfg(not(target_arch = "wasm32"))]
            link_checks: Vec::new(),
            finding_policy: self.finding_policy,
            path: self.path,
            revision: self.revision,
            evaluation_identities: self.identities,
            occurrence_identities: Identities::new(),
            body_start: 0,
            comparison: None,
            snapshot: self.snapshot,
            selected: self.selected,
            worker_targets: self.worker_targets,
            target_selections: self.target_selections,
            empty_targets: self.empty_targets,
            value_checks: self.value_checks,
            #[cfg(not(target_arch = "wasm32"))]
            document_reviews: self.document_reviews,
            partial_values: self.partial_values,
            inputs: self.inputs,
            completed,
            findings: self.findings,
            grouped_anchors: Vec::new(),
            failures: self.failures,
            outcomes: self.outcomes,
            execution_errors: self.execution_errors,
            skipped: Vec::new(),
            unread: self.unread,
            claim_analyses: self.claim_analyses,
        }
    }
}
