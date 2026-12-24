//! Derived, immutable claim overlay over artifact snapshots.
//!
//! Open-world fact-checking asks *is this claim true?* against the open web. A
//! claim is not a span-to-span relationship (that is [`crate::relationships`],
//! [ADR 0016](../docs/decisions/0016-relationship-overlay.md)); it is a
//! span-anchored, feature-bearing *concept*: a trimmed verifiable assertion with
//! the entities, dates, and quantities it names, plus model-derived judgments a
//! downstream rule reads.
//! [ADR 0023](../docs/decisions/0023-open-world-fact-checking.md) records the
//! choice of a stand-off typed-concept overlay, a sibling of the relationship
//! overlay and not the rule layer, following the
//! semantic-overlay survey.
//!
//! This module is **data only**: it holds the overlay and answers queries. The
//! features [`Feature`] carries ([`Claim::open_world_suitable`], [`Claim::salience`],
//! [`Claim::prior_contradicted`])
//! are produced by a resolver in the execution layer that calls a decision
//! model; this module never calls one, exactly as [`crate::relationships`] holds
//! a graph the host assembles. A `pup.ron` boundary keeps it that way.
//!
//! The overlay is built once and then immutable, consistent with the snapshot
//! immutability of [ADR 0002](../docs/decisions/0002-source-snapshots.md):
//! claims anchor to original-source byte spans and identity is snapshot-local.
//!
//! ```
//! use omnicaliber_core::claims::{Claim, ClaimOverlay, ExtractionState, Verdict};
//!
//! let mut overlay = ClaimOverlay::builder(ExtractionState::Present);
//! overlay.claim(Claim::new(0, 0..24, "Rust 1.0 shipped in 2015"));
//! let overlay = overlay.build();
//!
//! assert_eq!(overlay.claims().count(), 1);
//! assert!(overlay.is_complete());
//!
//! // A verdict is read off two independent probabilities, keeping a conflicting
//! // pair ("ambiguous") distinct from no evidence either way ("insufficient").
//! assert_eq!(Verdict::from_scores(0.95, 0.05, 0.5), Verdict::Supported);
//! assert_eq!(Verdict::from_scores(0.05, 0.05, 0.5), Verdict::InsufficientEvidence);
//! assert_eq!(Verdict::from_scores(0.95, 0.95, 0.5), Verdict::Ambiguous);
//! ```

use std::borrow::Cow;
use std::ops::Range;

/// A namespaced, versioned concept type. The vocabulary is **open** and
/// namespaced like [`crate::relationships::EdgeKind`]: [`ConceptKind::CLAIM`] is
/// one declared type, and a provider may declare others with [`ConceptKind::new`]
/// without changing this contract. The version suffix (`@1`) lets the schema
/// evolve without a silent reinterpretation of recorded concepts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConceptKind(Cow<'static, str>);

impl ConceptKind {
    /// A verifiable, span-anchored assertion, version 1.
    pub const CLAIM: Self = Self(Cow::Borrowed("claim/Claim@1"));

    /// Declare a concept kind from a namespaced, versioned identifier.
    #[must_use]
    pub fn new(identifier: impl Into<Cow<'static, str>>) -> Self {
        Self(identifier.into())
    }

    /// The namespaced identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Snapshot-local identity for a claim, stable within one overlay build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClaimId(pub usize);

/// A model-derived feature recorded on a concept: its value, the producer and
/// model that derived it, and an uncertainty in `0.0..=1.0`.
///
/// The provenance is part of the contract (the
/// semantic-overlay survey): a
/// derived feature carries who produced it and how unsure it is, so a consumer
/// can gate on confidence (the suitability gate fails closed on high uncertainty,
/// [ADR 0020](../docs/decisions/0020-mcp-budget-gated-paid-rules.md)) rather
/// than treating every label as certain.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature<T> {
    /// The derived value.
    pub value: T,
    /// The component that produced the feature (for example a rule id).
    pub producer: Cow<'static, str>,
    /// The decision-model identity behind the value.
    pub model: String,
    /// How unsure the producer is, in `0.0..=1.0` (0 = certain).
    pub uncertainty: f64,
}

impl<T> Feature<T> {
    /// Record a derived feature with its provenance.
    #[must_use]
    pub fn new(
        value: T,
        producer: impl Into<Cow<'static, str>>,
        model: impl Into<String>,
        uncertainty: f64,
    ) -> Self {
        Self {
            value,
            producer: producer.into(),
            model: model.into(),
            uncertainty,
        }
    }
}

/// Whether extraction ran, and what it found.
///
/// Distinguishing a failed extraction from an empty one is a correctness
/// requirement: an empty claim set read as "nothing to check" makes every
/// downstream omnicaliber/fact-check appear to pass, so a failure surfaces as incomplete
/// coverage rather than silence ([ADR 0023](../docs/decisions/0023-open-world-fact-checking.md)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtractionState {
    /// Extraction was not attempted for this artifact.
    Absent,
    /// Extraction was attempted but its completeness is unknown.
    Unknown,
    /// Extraction was attempted and failed; the claim set is incomplete.
    Failed,
    /// Extraction ran to completion; the claim set is exhaustive for this snapshot.
    Present,
}

/// A span-anchored typed claim concept.
///
/// `span` is a byte range in the artifact's original UTF-8 source
/// ([ADR 0002](../docs/decisions/0002-source-snapshots.md)); `text` is the
/// trimmed verifiable assertion a verdict attaches to, not the surrounding
/// sentence. `verifiable` targets objective, decidable claims rather than a
/// subjective importance score. `open_world_suitable` and `salience` are
/// model-derived features a downstream rule reads; they are `None` until a
/// resolver fills them.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    /// The concept type; [`ConceptKind::CLAIM`] for a first-party claim.
    pub kind: ConceptKind,
    /// Snapshot-local identity.
    pub id: ClaimId,
    /// Primary diagnostic anchor in the original UTF-8 source.
    pub span: Range<usize>,
    /// Remaining source fragments supporting the assertion, in source order.
    /// Together with `span`, these retain the claim across inline markup.
    pub supporting_spans: Vec<Range<usize>>,
    /// Paragraph identity within one extraction, for grouping eligible sentences.
    pub paragraph: usize,
    /// The trimmed verifiable assertion.
    pub text: String,
    /// Whether the claim is objective, specific, and decidable.
    pub verifiable: bool,
    /// Whether the claim may be checked against the open web (the egress gate),
    /// or `None` before the gate runs.
    pub open_world_suitable: Option<Feature<bool>>,
    /// How much the claim is worth checking, or `None` before it is assessed.
    pub salience: Option<Feature<f64>>,
    /// Probability, from the gate model's background knowledge alone, that the
    /// claim is false, or `None` when not assessed. It carries no citations.
    pub prior_contradicted: Option<Feature<f64>>,
}

impl Claim {
    /// A verifiable [`ConceptKind::CLAIM`] with no resolved features yet.
    #[must_use]
    pub fn new(id: usize, span: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            kind: ConceptKind::CLAIM,
            id: ClaimId(id),
            span,
            supporting_spans: Vec::new(),
            paragraph: id,
            text: text.into(),
            verifiable: true,
            open_world_suitable: None,
            salience: None,
            prior_contradicted: None,
        }
    }

    /// Whether this claim is cleared to be sent to a web-grounded verifier: it
    /// must be verifiable and its suitability feature must be present and `true`.
    /// A missing suitability feature fails closed (not suitable), so a claim is
    /// never sent to an external API before the egress gate has judged it.
    #[must_use]
    pub fn open_world_cleared(&self) -> bool {
        self.verifiable
            && self
                .open_world_suitable
                .as_ref()
                .is_some_and(|feature| feature.value)
    }

    /// The recorded salience, or `0.0` when none was assessed. A claim with no
    /// salience is never thrown away by a floor; the floor defaults to `0.0`.
    #[must_use]
    pub fn salience_value(&self) -> f64 {
        self.salience.as_ref().map_or(0.0, |feature| feature.value)
    }
}

/// A derived, immutable set of claim concepts for one artifact snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct ClaimOverlay {
    state: ExtractionState,
    claims: Vec<Claim>,
}

impl ClaimOverlay {
    /// Begin assembling an overlay whose extraction ran to the given state.
    #[must_use]
    pub fn builder(state: ExtractionState) -> ClaimOverlayBuilder {
        ClaimOverlayBuilder {
            state,
            claims: Vec::new(),
        }
    }

    /// Every claim in snapshot order.
    pub fn claims(&self) -> impl Iterator<Item = &Claim> {
        self.claims.iter()
    }

    /// The extraction state behind this overlay.
    #[must_use]
    pub fn state(&self) -> ExtractionState {
        self.state
    }

    /// Whether extraction is known to be exhaustive. An absence conclusion ("no
    /// unverified claims") is sound only when complete; otherwise a failed
    /// extraction would read as a clean document.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        matches!(self.state, ExtractionState::Present)
    }
}

/// Accumulates claims for a single overlay build, then freezes.
#[derive(Clone, Debug)]
pub struct ClaimOverlayBuilder {
    state: ExtractionState,
    claims: Vec<Claim>,
}

impl ClaimOverlayBuilder {
    /// Add a claim to the overlay under construction.
    pub fn claim(&mut self, claim: Claim) -> &mut Self {
        self.claims.push(claim);
        self
    }

    /// Freeze the accumulated claims into an immutable overlay.
    #[must_use]
    pub fn build(self) -> ClaimOverlay {
        ClaimOverlay {
            state: self.state,
            claims: self.claims,
        }
    }
}

/// The veracity outcome of checking a claim against evidence.
///
/// Four outcomes, read off two independent probabilities so a conflicting pair
/// of evidence ([`Verdict::Ambiguous`]) stays distinct from no evidence either
/// way ([`Verdict::InsufficientEvidence`]). A *retrieval failure* (the call
/// errored, or a grounded dialect returned no evidence) is **not** a verdict;
/// the omnicaliber/fact-check rule surfaces it separately so a capped or failed run never
/// reads as a clean conclusion ([ADR 0023](../docs/decisions/0023-open-world-fact-checking.md),
/// [ADR 0014](../docs/decisions/0014-finding-severity-and-confidence.md)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Evidence supports the claim.
    Supported,
    /// Evidence contradicts the claim.
    Contradicted,
    /// No evidence was found either way.
    InsufficientEvidence,
    /// Evidence both supports and contradicts the claim.
    Ambiguous,
}

impl Verdict {
    /// Map a `supported` and a `contradicted` probability to a verdict, each
    /// judged against an inclusive `threshold` in `0.0..=1.0`. The threshold is
    /// model-specific and needs calibration, like every decision threshold
    /// (pluggable-decision-models survey).
    #[must_use]
    pub fn from_scores(supported: f64, contradicted: f64, threshold: f64) -> Self {
        match (supported >= threshold, contradicted >= threshold) {
            (true, false) => Self::Supported,
            (false, true) => Self::Contradicted,
            (false, false) => Self::InsufficientEvidence,
            (true, true) => Self::Ambiguous,
        }
    }

    /// A stable identifier for use as a `finding_code`.
    #[must_use]
    pub const fn finding_code(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Contradicted => "contradicted",
            Self::InsufficientEvidence => "insufficient-evidence",
            Self::Ambiguous => "ambiguous",
        }
    }
}

/// Identity of one ephemeral analysis capture in this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnalysisId(usize);

/// A claim reference is meaningful only within its owning capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaimReference {
    /// Owning analysis capture.
    pub analysis: AnalysisId,
    /// Overlay-local claim identity.
    pub claim: ClaimId,
}

/// Recorded execution of the suitability, salience, and prior request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeatureStatus {
    /// Extraction ran without requesting model-derived features.
    NotRequested,
    /// The request was planned without evaluation.
    Planned,
    /// Both features were evaluated.
    Completed,
    /// The request failed; features remain absent.
    Failed(String),
}

/// What happened after the gate, independently of finding visibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationStatus {
    /// No verification was requested for this candidate.
    NotRequested,
    /// The gate withheld this candidate.
    Withheld,
    /// The salience floor excluded this candidate.
    Skipped,
    /// Verification was planned without evaluation.
    Planned,
    /// Verification produced a verdict.
    Verdict(Verdict),
    /// The gate model's background knowledge alone judged the claim false, so
    /// the verifier was not called. This conclusion has no retrieved evidence.
    PriorContradicted,
    /// Verification failed to establish evidence.
    Failed,
}

/// Execution and source evidence for one materialized claim.
#[derive(Clone, Debug)]
pub struct ClaimEvaluation {
    /// Suitability, salience, and the background-knowledge prior are evaluated together.
    pub features: FeatureStatus,
    /// Recorded verification outcome.
    pub verification: VerificationStatus,
    /// Original evidence for every source fragment, or an explicit mapping error.
    pub evidence: Vec<Result<crate::artifacts::evidence::Evidence, String>>,
}

/// Ephemeral analysis of one prose artifact. No persistence format is implied.
/// Hosts retain their logical artifact identity alongside this capture.
#[derive(Clone, Debug)]
pub struct ClaimAnalysis {
    id: AnalysisId,
    /// Exact analysis text identity; original evidence may name a derived source.
    pub snapshot: crate::artifacts::evidence::Snapshot,
    /// Selected structured field, if extraction covers only that field.
    /// Otherwise scope is the adapter's eligible prose, excluding suppressions.
    pub structured: Option<crate::artifacts::structured::RecordLocation>,
    /// The exact overlay consumed by fact-checking.
    pub overlay: ClaimOverlay,
    /// Evaluations in the same order as the overlay's claims.
    pub evaluations: Vec<ClaimEvaluation>,
    /// Candidates excluded by suppression, without retaining their text.
    pub suppressed_candidates: usize,
    /// Extraction or setup errors, independent of feature failures.
    pub errors: Vec<String>,
}

impl ClaimAnalysis {
    /// Start an analysis bound to this source before extraction or model evaluation.
    #[must_use]
    pub fn new(source: &str) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Self {
            id: AnalysisId(NEXT.fetch_add(1, Ordering::Relaxed)),
            snapshot: crate::artifacts::evidence::Snapshot::new(source.as_bytes()),
            structured: None,
            overlay: ClaimOverlay::builder(ExtractionState::Absent).build(),
            evaluations: Vec::new(),
            suppressed_candidates: 0,
            errors: Vec::new(),
        }
    }

    /// Qualify a local ID with this capture's identity.
    #[must_use]
    pub fn reference(&self, claim: ClaimId) -> ClaimReference {
        ClaimReference {
            analysis: self.id,
            claim,
        }
    }

    /// Resolve a reference only in its owning capture.
    #[must_use]
    pub fn claim(&self, reference: ClaimReference) -> Option<&Claim> {
        (reference.analysis == self.id)
            .then(|| {
                self.overlay
                    .claims()
                    .find(|claim| claim.id == reference.claim)
            })
            .flatten()
    }

    /// Check the analysis text before navigating its byte ranges.
    /// Hosts must also check the owning logical artifact and current run.
    #[must_use]
    pub fn matches_source(&self, source: &str) -> bool {
        self.snapshot == crate::artifacts::evidence::Snapshot::new(source.as_bytes())
    }
}

/// Extract sentence candidates and source evidence without model judgments.
/// The caller decides which source offsets to include; excluded text is not retained.
pub fn extract(
    document: &(impl crate::artifacts::text::ProseArtifact + ?Sized),
    include: impl Fn(usize) -> bool,
) -> ClaimAnalysis {
    let mut analysis = ClaimAnalysis::new(document.source());
    let prose = document.prose();
    let candidates = extract_candidates(&prose, &include, &mut analysis);
    let state = if analysis.errors.is_empty() {
        ExtractionState::Present
    } else {
        ExtractionState::Failed
    };
    let mut overlay = ClaimOverlay::builder(state);
    for (index, (paragraph, occurrence)) in candidates.into_iter().enumerate() {
        let mut claim = Claim::new(
            index,
            occurrence.spans[0].clone(),
            prose.text()[occurrence.text].to_owned(),
        );
        claim.paragraph = paragraph;
        claim.supporting_spans = occurrence.spans.into_iter().skip(1).collect();
        let evidence = std::iter::once(&claim.span)
            .chain(&claim.supporting_spans)
            .map(|span| document.resolve_evidence(span.clone()))
            .collect();
        overlay.claim(claim);
        analysis.evaluations.push(ClaimEvaluation {
            features: FeatureStatus::NotRequested,
            verification: VerificationStatus::NotRequested,
            evidence,
        });
    }
    analysis.overlay = overlay.build();
    analysis
}

fn extract_candidates(
    prose: &crate::artifacts::prose::ProseView,
    include: &impl Fn(usize) -> bool,
    analysis: &mut ClaimAnalysis,
) -> Vec<(usize, crate::artifacts::prose::Occurrence)> {
    let mut candidates = Vec::new();
    for (paragraph, range) in sentences(prose) {
        match prose.occurrence(range) {
            Ok(occurrence) => {
                if include(occurrence.spans[0].start) {
                    candidates.push((paragraph, occurrence));
                } else {
                    analysis.suppressed_candidates += 1;
                }
            }
            Err(error) => {
                analysis.errors.push(error.to_string());
            }
        }
    }

    candidates
}

/// Trimmed sentence ranges. A sentence never spans an adapter block break (a
/// heading and its paragraph) or a blank line in plain-text and transcript prose.
fn sentences(prose: &crate::artifacts::prose::ProseView) -> Vec<(usize, Range<usize>)> {
    static BLANK_LINE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\n[^\S\n]*\n\s*")
            .unwrap_or_else(|error| panic!("invalid built-in blank-line pattern: {error}"))
    });
    let text = prose.text();
    let mut ranges = Vec::new();
    for block in prose.blocks() {
        let mut paragraph_start = block.start;
        let paragraph_ends = BLANK_LINE
            .find_iter(&text[block.clone()])
            .map(|blank| (block.start + blank.start(), block.start + blank.end()))
            .chain([(block.end, block.end)]);
        for (paragraph_end, next) in paragraph_ends {
            let mut offset = paragraph_start;
            for chunk in text[paragraph_start..paragraph_end].split_inclusive(['.', '!', '?']) {
                let start = offset + chunk.len() - chunk.trim_start().len();
                offset += chunk.len();
                let end = offset - (chunk.len() - chunk.trim_end().len());
                // Punctuation alone, such as a Markdown table's `|`, states nothing.
                if start < end && text[start..end].contains(char::is_alphanumeric) {
                    ranges.push((paragraph_start, start..end));
                }
            }
            paragraph_start = next;
        }
    }
    ranges
}
