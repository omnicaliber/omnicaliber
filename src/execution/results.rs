//! Snapshot-bound findings and completion errors, without execution dependencies.
use crate::accounting::context::RequestContext;
use crate::artifacts::evidence::ArtifactRef;
use crate::artifacts::prose::FrequencyResult;
use serde::Serialize;
use std::ops::Range;

/// A related location supporting a finding, in the finding's own snapshot or in
/// another artifact.
///
/// `related` carried only same-snapshot spans until the relationship overlay
/// needed to point a finding at a fragment in a *different* artifact
/// ([ADR 0022](../../docs/decisions/0022-relationship-check-contract.md)): a
/// stale reference names the current ADR, a coverage finding names the covering
/// test. A cross-artifact location is identified by its logical [`ArtifactRef`], not
/// a span in the inspected document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum RelatedLocation {
    /// A span in the same snapshot as the finding's primary span. Grounds against
    /// the inspected document, exactly as a bare related span did before.
    SameArtifact(Range<usize>),
    /// A field in this snapshot, retaining identity even when envelopes coincide.
    Structured {
        /// Original source envelope.
        span: Range<usize>,
        /// Identity and precision of this operand.
        address: crate::artifacts::structured::RecordLocation,
    },
    /// A fragment in another artifact snapshot. `anchor` is the relationship's
    /// byte span in *that* artifact's coordinates, when the edge recorded one;
    /// it is provenance, not a span in the inspected document.
    CrossArtifact {
        /// Logical identity of the other artifact snapshot.
        artifact: ArtifactRef,
        /// Byte span within `artifact`, when known.
        anchor: Option<Range<usize>>,
    },
    /// An external web source cited as grounding for a verdict (ADR 0023). A URL
    /// is not a snapshot [`ArtifactRef`], so a citation carries its own address and
    /// excerpts: provenance recorded with the finding, never a span in any
    /// inspected artifact.
    ExternalCitation {
        /// Source webpage address.
        url: String,
        /// Page heading, when the provider supplied one.
        title: Option<String>,
        /// Passages the provider relied on.
        excerpts: Vec<String>,
    },
}

/// Check-local diagnostic with representation-relative spans.
/// Capture a `GroundedFinding` before storing or composing across snapshots.
#[derive(Clone, Debug)]
pub struct Finding {
    /// Stable rule identifier.
    pub rule_id: crate::rule_id::RuleId,
    /// Stable code for the kind of finding within the rule.
    pub finding_code: Option<std::borrow::Cow<'static, str>>,
    /// Configured reference type that matched this occurrence, if any.
    pub reference_type: Option<String>,
    /// Structured record and field identity, when the input supplies it.
    pub structured: Option<crate::artifacts::structured::RecordLocation>,
    /// Human-readable explanation.
    pub message: String,
    /// Primary half-open UTF-8 span in the inspected representation.
    pub span: Range<usize>,
    /// Additional fragments supporting a relational finding, same-snapshot or
    /// cross-artifact.
    pub related: Vec<RelatedLocation>,
    /// Aggregate measurement and all supporting occurrences, when applicable.
    pub frequency: Option<FrequencyResult>,
    /// Certainty in the diagnosis, as a raw model probability in `0.0..=1.0`.
    /// `None` for deterministic checks and aggregate judgments that carry no
    /// single calibrated probability. A separate axis from severity: confidence
    /// is produced by the check, severity is assigned by policy. Never fold one
    /// into the other.
    pub confidence: Option<f64>,
    /// Optional machine-applicable remedy (ADR 0019), absent when the rule only
    /// diagnoses. Its edit spans are original-source byte ranges, the same
    /// coordinates as `span`, so the fix engine can apply them without remapping.
    /// Safety is orthogonal to severity and confidence.
    pub fix: Option<crate::execution::fix::Fix>,
}

/// Canonical identity used by check-local and captured findings.
pub trait FindingOrder {
    /// Source offset, rule identity, optional check identity, and diagnostic message.
    fn order_key(&self) -> (usize, &str, Option<&str>, &str);
}
impl FindingOrder for Finding {
    fn order_key(&self) -> (usize, &str, Option<&str>, &str) {
        (
            self.span.start,
            self.rule_id.as_str(),
            self.finding_code.as_deref(),
            &self.message,
        )
    }
}
impl FindingOrder for super::run_results::Diagnostic {
    fn order_key(&self) -> (usize, &str, Option<&str>, &str) {
        (
            self.primary().span.start,
            &self.rule_id,
            self.finding_code.as_deref(),
            &self.message,
        )
    }
}
impl<T: FindingOrder> FindingOrder for &T {
    fn order_key(&self) -> (usize, &str, Option<&str>, &str) {
        T::order_key(*self)
    }
}

/// Order findings by source offset, rule, check, and message at every boundary.
pub fn order_findings<T: FindingOrder>(findings: &mut [T]) {
    findings.sort_by(|left, right| left.order_key().cmp(&right.order_key()));
}

/// Stage that failed before or during structured evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum AnalysisStage {
    /// Input parsing retained an invalid record.
    Parsing,
    /// Selected rules or field configuration are unsupported.
    Configuration,
    /// Record, identity, or field selection failed.
    Selection,
    /// Policy evaluation could not complete.
    Evaluation,
    /// A suppression comment has a mistake.
    Suppressions,
}

/// Content-free attribution for a local failure.
#[derive(Clone, Debug, Serialize)]
pub struct LocalFailureContext {
    /// Identity of the original artifact bytes.
    pub artifact: crate::artifacts::evidence::Snapshot,
    /// Analysis operation that failed.
    pub stage: AnalysisStage,
    /// All selected rules affected by this failure.
    pub rule_ids: Vec<String>,
}

/// A failure with caller attribution and the origin of shared work, when known.
#[derive(Clone, Debug, Serialize)]
pub struct ExecutionError {
    /// Selector that failed or returned no required matches.
    #[serde(skip)]
    pub selection_failure: Option<Box<super::run_results::SelectionFailure>>,
    /// Validated scores from siblings of failed questions in a prose batch.
    #[serde(skip)]
    pub partial_scores: Option<Box<std::collections::BTreeMap<String, f64>>>,
    /// Explanation without provider response bodies or credentials.
    pub message: String,
    /// Logical caller affected by this failure; absent for local errors.
    /// This and `origin` are boxed to keep `Result<_, ExecutionError>` small.
    pub context: Option<Box<RequestContext>>,
    /// Request that performed shared work; its attempts may appear in the ledger.
    pub origin: Option<Box<RequestContext>>,
    /// Local analysis attribution, independent of remote request identity.
    pub local: Option<LocalFailureContext>,
    /// Where the evaluation stopped, when it got as far as one target.
    pub stopped: Option<Box<Stopped>>,
}
/// One target whose evaluation ended without a pass or a finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stopped {
    /// The target, as a byte span of the checked document.
    pub span: Range<usize>,
    /// Failed work, or completed work that supports no conclusion.
    pub status: super::run_results::OutcomeStatus,
    /// Measurements behind an inconclusive status, such as model scores.
    pub detail: Option<String>,
    /// Other evidence a reader needs to settle the question.
    pub related: Vec<RelatedLocation>,
}
impl ExecutionError {
    /// A judgment that completed without supporting a pass or a finding.
    /// It still leaves its rule incomplete.
    #[must_use]
    pub fn inconclusive(
        message: impl Into<String>,
        span: Range<usize>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            stopped: Some(Box::new(Stopped {
                span,
                status: super::run_results::OutcomeStatus::Inconclusive,
                detail: Some(detail.into()),
                related: Vec::new(),
            })),
            ..Self::from(message.into())
        }
    }
    /// Name the target whose evaluation failed.
    #[must_use]
    pub fn at(mut self, span: Range<usize>) -> Self {
        self.stopped = Some(Box::new(Stopped {
            span,
            status: super::run_results::OutcomeStatus::Failed,
            detail: None,
            related: Vec::new(),
        }));
        self
    }
    /// Cite evidence beside the target. Without a target, there is nothing to
    /// place it beside, so this has no effect.
    #[must_use]
    pub fn citing(mut self, related: RelatedLocation) -> Self {
        if let Some(stopped) = &mut self.stopped {
            stopped.related.push(related);
        }
        self
    }
    pub(crate) fn for_caller(mut self, context: &RequestContext) -> Self {
        self.context = Some(Box::new(context.clone()));
        self
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn from_request(message: String, context: &RequestContext) -> Self {
        Self {
            selection_failure: None,
            partial_scores: None,
            message,
            context: Some(Box::new(context.clone())),
            origin: Some(Box::new(context.clone())),
            local: None,
            stopped: None,
        }
    }
}
impl From<String> for ExecutionError {
    fn from(message: String) -> Self {
        Self {
            selection_failure: None,
            partial_scores: None,
            message,
            context: None,
            origin: None,
            local: None,
            stopped: None,
        }
    }
}
impl From<&str> for ExecutionError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
impl std::ops::Deref for ExecutionError {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}
impl std::fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(context) = &self.context {
            write!(
                f,
                " [request {}, artifact {:?}, rule {}]",
                context.request_id, context.artifact, context.rule_id
            )?;
        }
        if let Some(origin) = &self.origin
            && self.context.as_ref() != Some(origin)
        {
            write!(f, " [origin request {}]", origin.request_id)?;
        }
        Ok(())
    }
}
impl std::error::Error for ExecutionError {}

/// Immutable finding with primary, related, and aggregate evidence captured together.
#[derive(Clone, Debug)]
pub struct GroundedFinding {
    finding: Finding,
    evidence: FindingEvidence,
}

/// Captured provenance for one related location: resolved evidence for a
/// same-snapshot span, or the identity and unresolved anchor of a cross-artifact
/// fragment whose bytes were not in hand at grounding time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum RelatedEvidence {
    /// Evidence resolved against the inspected document.
    SameArtifact(crate::artifacts::evidence::Evidence),
    /// Captured field evidence with its own identity and precision.
    Structured {
        /// Original source evidence.
        evidence: crate::artifacts::evidence::Evidence,
        /// Logical field address.
        address: crate::artifacts::structured::RecordLocation,
    },
    /// A cross-artifact fragment, carried as provenance rather than validated,
    /// since the other artifact's bytes are not available here.
    CrossArtifact {
        /// Logical identity of the other artifact snapshot.
        artifact: ArtifactRef,
        /// Byte span within `artifact`, when known.
        anchor: Option<Range<usize>>,
    },
    /// An external web source behind a grounded verdict, carried as provenance:
    /// its URL and excerpts are not spans in any inspected artifact (ADR 0023).
    ExternalCitation {
        /// Source webpage address.
        url: String,
        /// Page heading, when the provider supplied one.
        title: Option<String>,
        /// Passages the provider relied on.
        excerpts: Vec<String>,
    },
}

/// Serializable provenance, retaining the diagnostic roles of each fragment.
#[derive(Clone, Debug, Serialize)]
pub struct FindingEvidence {
    primary: crate::artifacts::evidence::Evidence,
    related: Vec<RelatedEvidence>,
    occurrences: Vec<Vec<crate::artifacts::evidence::Evidence>>,
}
impl GroundedFinding {
    /// Resolve every span against the inspected representation before composition.
    ///
    /// # Errors
    /// Rejects any invalid, unsupported, or ungrounded span.
    pub fn capture(
        document: &(impl crate::artifacts::text::TextSource + ?Sized),
        finding: Finding,
    ) -> Result<Self, String> {
        let resolve = |span| {
            let mut evidence = document.resolve_evidence(span)?;
            if finding
                .structured
                .as_ref()
                .is_some_and(|address| address.coarse)
            {
                evidence.coarse();
            }
            Ok::<_, String>(evidence)
        };
        let primary = resolve(finding.span.clone())?;
        let related = finding
            .related
            .iter()
            .map(|location| match location {
                RelatedLocation::SameArtifact(span) => {
                    resolve(span.clone()).map(RelatedEvidence::SameArtifact)
                }
                RelatedLocation::Structured { span, address } => {
                    let mut evidence = document.resolve_evidence(span.clone())?;
                    if address.coarse {
                        evidence.coarse();
                    }
                    Ok(RelatedEvidence::Structured {
                        evidence,
                        address: address.clone(),
                    })
                }
                RelatedLocation::CrossArtifact { artifact, anchor } => {
                    Ok(RelatedEvidence::CrossArtifact {
                        artifact: artifact.clone(),
                        anchor: anchor.clone(),
                    })
                }
                RelatedLocation::ExternalCitation {
                    url,
                    title,
                    excerpts,
                } => Ok(RelatedEvidence::ExternalCitation {
                    url: url.clone(),
                    title: title.clone(),
                    excerpts: excerpts.clone(),
                }),
            })
            .collect::<Result<_, _>>()?;
        let occurrences = finding
            .frequency
            .as_ref()
            .map(|frequency| {
                frequency
                    .occurrences
                    .iter()
                    .map(|occurrence| {
                        occurrence
                            .spans
                            .iter()
                            .cloned()
                            .map(&resolve)
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            finding,
            evidence: FindingEvidence {
                primary,
                related,
                occurrences,
            },
        })
    }
    /// Check-local fields; immutable so coordinates cannot drift from evidence.
    #[must_use]
    pub fn finding(&self) -> &Finding {
        &self.finding
    }
    /// Captured provenance, safe to serialize without original artifact contents.
    #[must_use]
    pub fn evidence(&self) -> &FindingEvidence {
        &self.evidence
    }
    /// Verify both original and derived identities, and every mapping.
    ///
    /// # Errors
    /// Rejects a different snapshot, extraction, or mapping.
    pub fn validate(
        &self,
        document: &(impl crate::artifacts::text::TextSource + ?Sized),
    ) -> Result<(), String> {
        let other = Self::capture(document, self.finding.clone())?;
        if self.evidence.primary != other.evidence.primary
            || self.evidence.related != other.evidence.related
            || self.evidence.occurrences != other.evidence.occurrences
        {
            return Err("finding snapshot or representation mismatch".into());
        }
        Ok(())
    }
}

impl FindingEvidence {
    /// Primary diagnostic evidence.
    #[must_use]
    pub fn primary(&self) -> &crate::artifacts::evidence::Evidence {
        &self.primary
    }
}
