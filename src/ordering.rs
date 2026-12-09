//! Ordering rules: Dwyer property-specification patterns over a linear trace.
//!
//! Most rules ask a *point-in-time* question: is this title too long, does this
//! link resolve. Neither can express a constraint on *order*, that one thing
//! must appear **before** or **after** another. That is the whole of a large,
//! well-studied rule family. "An acronym must be expanded before its first bare
//! use" and "a term must be defined before it is used" are the same shape as the
//! oldest property in temporal reasoning: *S precedes P*. The
//! `omnicaliber/acronym-expansion` rule in `rules-standard` checks the first of
//! these with [`Check::precedence`] and [`Check::bounded_existence`].
//!
//! The temporal/ordering research
//! argues the engine should borrow Dwyer, Avrunin, and Corbett's **property
//! specification patterns** (a small named catalog that covers over 90% of real
//! temporal specs) rather than raw linear temporal logic, which the pattern
//! literature itself calls the usability problem. So this module exposes the
//! *named patterns* ([`Pattern`]) over a [`Scope`], never LTL formulae.
//!
//! The load-bearing claim of that research is that a linter needs no model
//! checker. Model checking is expensive because a *program* has a branching,
//! unbounded state space of all possible executions. A *document* in reading
//! order is exactly one finite, fully known **trace**; checking a temporal
//! property against one known trace is runtime verification done statically, and
//! it costs a single pass with bounded state. So the engine here is a linear
//! sweep, not a state-space exploration.
//!
//! This covers the linear-trace cases. The branching cases (precedence as
//! *dominance* over the [relationship overlay](crate::relationships)'s graph,
//! where "before" means "before on every path") reuse that overlay's
//! `chain_head`/`neighbors` primitives, and the `stale_adr_references` example
//! there is already a precedence rule over supersession edges.
//!
//! A pattern may also carry a **metric bound** ([`Metric`]): not just "the
//! disclosure precedes the claim" but "within N of it", the bounded-eventually
//! operator of metric temporal logic. The bound is a single delta comparison added
//! to the same linear pass. Like the clock-free half, this follows the three-valued
//! monitorability discipline online MTL monitors use: a finding is a *definite*
//! violation (bad prefix), *clean* (good prefix), or *inconclusive* when a finite
//! or unmeasured trace cannot decide it. See
//! [ADR 0021](../docs/decisions/0021-metric-temporal-ordering.md).
//!
//! # Example: an acronym must be expanded before its first bare use
//!
//! ```
//! use omnicaliber_core::ordering::{Check, Observation, Proposition, Subject, Trace};
//!
//! let expand = Proposition::new("acronym.expansion");
//! let bare = Proposition::new("acronym.bare-use");
//! // "A term is not used until it is defined": the expansion must precede the use.
//! let rule = Check::precedence(expand.clone(), bare.clone());
//!
//! // "...Fast Fourier Transform (FFT)... the FFT ..." — expansion precedes use.
//! let good = Trace::ordered(vec![
//!     Observation::subject(expand.clone(), Subject::new("FFT"), 3..28),
//!     Observation::subject(bare.clone(), Subject::new("FFT"), 45..48),
//! ])
//! .complete(true);
//! assert!(rule.evaluate(&good).is_clean());
//!
//! // "...the FFT algorithm... Fast Fourier Transform (FFT)..." — used first.
//! let bad = Trace::ordered(vec![
//!     Observation::subject(bare, Subject::new("FFT"), 4..7),
//!     Observation::subject(expand, Subject::new("FFT"), 20..45),
//! ])
//! .complete(true);
//! let report = rule.evaluate(&bad);
//! assert_eq!(report.violations.len(), 1);
//! assert_eq!(report.violations[0].span, Some(4..7));
//! ```

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::ops::Range;

/// A metric coordinate on a trace's measurement axis, as an integer count of that
/// axis's smallest unit.
///
/// This is the clock the plain ordering engine lacks: it turns "the disclaimer is
/// *before* the claim" into "the disclaimer is *within N of* the claim", the
/// bounded-eventually operator `◇[0,N]` of metric temporal logic. Over a finite,
/// fully known trace that bound is still one linear pass with a delta comparison,
/// not a model checker, exactly as [ADR 0018](../docs/decisions/0018-ordering-rules.md)
/// argued for the clock-free half; the metric increment is
/// [ADR 0021](../docs/decisions/0021-metric-temporal-ordering.md).
///
/// The magnitude is an **integer**, not a float, for three reasons: it keeps
/// [`Observation`] and [`Trace`] `Eq`/`Ord`/`Hash`; comparisons stay a total order
/// with no NaN or float-ordering footgun; and the one unavoidable rounding (a
/// provider's `f64` seconds to whole milliseconds, [`Metric::from_seconds`]) happens
/// once at trace-build time rather than accumulating. WebVTT/SRT (integer
/// milliseconds) and `FFmpeg`'s integer-plus-rational timecodes are the precedent.
///
/// **The variant is the unit.** A bound and a coordinate only compare when they are
/// the same variant; a mismatch (a `Milliseconds` bound against a `Bytes`
/// coordinate) silently fails to apply, mirroring the open [`Proposition`]/
/// [`EdgeKind`](crate::relationships::EdgeKind) vocabulary where a mistyped token
/// fails to match rather than erroring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Metric {
    /// Time on an audio/media timeline, in whole milliseconds. Millisecond
    /// resolution covers the strictest target the research names (FCC caption-sync
    /// drift ≤100 ms).
    Milliseconds(u64),
    /// Reading distance in UTF-8 bytes, for prose with no clock ("a disclosure
    /// within N characters of the claim it gates"). Populated from an observation's
    /// byte span; it is a proxy for the reading distance a human means by "near".
    Bytes(u64),
    /// Frames on a video timeline. Reserved for the video/cross-track increment,
    /// which also needs a rational frame rate for any seconds↔frames conversion
    /// (NTSC `30000/1001`); not produced by any extractor yet.
    Frames(u64),
}

impl Metric {
    /// A time coordinate from a provider's `f64` seconds, rounded to whole
    /// milliseconds. `None` for a non-finite, negative, or out-of-range value, so a
    /// bad timecode yields no coordinate (plain ordering) rather than a wrong one.
    /// This is the single place a float enters the metric engine.
    #[must_use]
    pub fn from_seconds(seconds: f64) -> Option<Self> {
        if !seconds.is_finite() || seconds < 0.0 {
            return None;
        }
        let millis = (seconds * 1000.0).round();
        if millis >= 2.0_f64.powi(64) {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "guarded finite, non-negative, and < 2^64 just above"
        )]
        Some(Self::Milliseconds(millis as u64))
    }

    /// The scalar magnitude, unit discarded. Only meaningful against another
    /// coordinate known to share this one's unit.
    const fn ticks(self) -> u64 {
        match self {
            Self::Milliseconds(n) | Self::Bytes(n) | Self::Frames(n) => n,
        }
    }

    /// Whether `self` and `other` are the same unit, so a delta between them means
    /// something.
    fn same_unit(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// The non-negative distance from an `earlier` coordinate to this one, or `None`
    /// when the units differ or `earlier` is actually later (so it cannot be
    /// measured as a forward gap).
    fn gap_from(self, earlier: Self) -> Option<u64> {
        if !self.same_unit(earlier) {
            return None;
        }
        self.ticks().checked_sub(earlier.ticks())
    }
}

/// The role an [`Observation`] plays, as a namespaced identifier.
///
/// A proposition names *what was observed at this position* in the trace: an
/// acronym expansion, a bare acronym use, a definition, a disclaimer, a `TODO`
/// marker. It is the typed-token vocabulary the research insists rules be
/// authored against, instead of raw temporal logic. The vocabulary is **open**:
/// a domain or provider declares its own with [`Proposition::new`], mirroring the
/// open [`EdgeKind`](crate::relationships::EdgeKind) vocabulary of the overlay.
///
/// Identifiers should be namespaced to avoid collision; the identifier is
/// compared whole, so `acme.use` and `core.use` are distinct.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Proposition(Cow<'static, str>);

impl Proposition {
    /// Declare a proposition from a namespaced identifier. Accepts a `'static`
    /// string for zero-allocation static propositions, or an owned `String` for
    /// identifiers computed at runtime.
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

/// The identity that pairs related observations, for example the acronym `FFT`
/// or the defined term `Confidential Information`.
///
/// Two observations are about the same thing when their subjects are equal. A
/// precedence rule pairs each use with *its own* definition by subject, so one
/// undefined term does not mask another. An observation with no subject
/// ([`Observation::anonymous`]) pairs only with other subject-less observations,
/// which is the right behaviour for global one-of-a-kind markers.
///
/// What counts as "the same" subject for prose (case, pluralization,
/// hyphenation) is the caller's normalization decision, shared with
/// terminology matching; this type stores the already-normalized key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subject(String);

impl Subject {
    /// A subject identity from its normalized key.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// The normalized key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One observation at a position in the trace: what was seen, what it is about,
/// and where it sits in the source snapshot.
///
/// Observations are supplied in **trace order** (reading order for a document,
/// the timecode order for a transcript). The byte [`span`](Observation::span)
/// anchors a finding to original source per
/// [ADR 0007](../docs/decisions/0007-original-evidence.md); it is not used to
/// order observations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// What was observed here.
    pub proposition: Proposition,
    /// The subject this observation is about, or `None` for a subject-less marker.
    pub subject: Option<Subject>,
    /// Byte span of the observation in its source snapshot.
    pub span: Range<usize>,
    /// Where this observation sits on the trace's metric axis (a transcript
    /// timecode, a frame index, a reading offset), or `None` for an untimed
    /// document. A metric bound can only measure a pair of observations that both
    /// carry a coordinate in the bound's unit; without one, only the clock-free
    /// ordering applies. Set with [`Observation::at`].
    pub at: Option<Metric>,
}

impl Observation {
    /// An observation about a specific [`Subject`], with no metric coordinate.
    #[must_use]
    pub fn subject(proposition: Proposition, subject: Subject, span: Range<usize>) -> Self {
        Self {
            proposition,
            subject: Some(subject),
            span,
            at: None,
        }
    }

    /// A subject-less observation (a one-of-a-kind marker such as a `TODO` or a
    /// recording-consent statement), with no metric coordinate.
    #[must_use]
    pub fn anonymous(proposition: Proposition, span: Range<usize>) -> Self {
        Self {
            proposition,
            subject: None,
            span,
            at: None,
        }
    }

    /// Place this observation at a metric coordinate, so a bounded pattern can
    /// measure its distance to another. The caller is responsible for the
    /// coordinate's unit matching the rest of the trace.
    #[must_use]
    pub const fn at(mut self, at: Metric) -> Self {
        self.at = Some(at);
        self
    }
}

/// An ordered trace of observations, with whether the analyzed scope is complete.
///
/// Completeness is carried, not assumed, exactly as for the
/// [relationship overlay](crate::relationships::RelationshipGraph::is_complete)
/// and reference [`Scope`](crate::references::Scope). An incomplete trace can
/// prove a bad ordering it *sees* but cannot prove a required observation is
/// *absent* rather than merely out of scope, so absence-flavored findings on an
/// incomplete trace are reported as [`Report::inconclusive`] instead of a false
/// positive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    observations: Vec<Observation>,
    complete: bool,
}

impl Trace {
    /// A trace from observations already in trace order. The trace is marked
    /// incomplete until [`complete`](Trace::complete) says otherwise.
    #[must_use]
    pub fn ordered(observations: Vec<Observation>) -> Self {
        Self {
            observations,
            complete: false,
        }
    }

    /// Declare whether every observation in the analyzed scope is present.
    #[must_use]
    pub const fn complete(mut self, complete: bool) -> Self {
        self.complete = complete;
        self
    }

    /// Whether the analyzed scope is complete. See [`Trace`].
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// The observations in trace order.
    #[must_use]
    pub fn observations(&self) -> &[Observation] {
        &self.observations
    }
}

/// Where in the trace a [`Pattern`] must hold: the Dwyer scope, trimmed to the
/// legible end of its usability curve.
///
/// The research flags the full five-scope matrix (Global, Before R, After Q,
/// Between Q and R, After Q until R) as the authoring usability cliff, and
/// recommends shipping **Global plus one optional boundary fragment**. So this
/// enum stops at a single boundary. The boundary is located by the *first*
/// observation carrying the boundary proposition.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scope {
    /// The whole trace.
    Global,
    /// From the first observation of the boundary proposition to the end. If the
    /// boundary never occurs the scope does not exist, and the check is
    /// vacuously satisfied (there is no "after" an event that did not happen, so
    /// there is nothing to require, not even an [`Existence`](Pattern::Existence)).
    After(Proposition),
    /// From the start up to, but not including, the first observation of the
    /// boundary proposition. If the boundary never occurs the scope is the whole
    /// trace (everything seen is "before" an event that has not happened yet).
    Before(Proposition),
}

impl Scope {
    /// The half-open index window `[start, end)` into `observations` this scope
    /// selects, or `None` when the scope **does not exist** so every pattern is
    /// vacuously satisfied. Only an [`After`](Scope::After) boundary that never
    /// occurs yields `None`; a defined scope (including a `Before` boundary that
    /// never occurs, which is the whole trace) is always `Some`, possibly empty.
    fn window(&self, observations: &[Observation]) -> Option<(usize, usize)> {
        let position = |boundary: &Proposition| {
            observations
                .iter()
                .position(|observation| &observation.proposition == boundary)
        };
        match self {
            Self::Global => Some((0, observations.len())),
            Self::After(boundary) => position(boundary).map(|start| (start, observations.len())),
            Self::Before(boundary) => {
                Some(position(boundary).map_or((0, observations.len()), |end| (0, end)))
            }
        }
    }
}

/// A named property-specification pattern. This is the DSL vocabulary to author
/// against; each pattern compiles internally to a single-pass query over the
/// trace. The two order patterns ([`Precedence`](Pattern::Precedence),
/// [`Response`](Pattern::Response)) pair observations by [`Subject`]; the three
/// occurrence patterns count them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Pattern {
    /// `[](!P)`: the proposition never occurs in scope. Every occurrence seen is
    /// a violation. The headline case is a `TODO`/`DRAFT` marker that must not
    /// survive into a published scope.
    Absence {
        /// The proposition that must not occur.
        proposition: Proposition,
    },
    /// `<>P`: the proposition occurs at least once in scope. A dead glossary
    /// definition (defined, never used) is the dual this catches. On an
    /// incomplete trace a zero count is inconclusive, not a violation.
    Existence {
        /// The proposition that must occur at least once.
        proposition: Proposition,
    },
    /// `P` occurs at most `at_most` times, counted **per subject**. "An acronym is
    /// expanded at most once" is `at_most: 1`; re-expansions beyond the limit are
    /// the violations.
    BoundedExistence {
        /// The proposition whose occurrences are counted.
        proposition: Proposition,
        /// The inclusive upper bound on occurrences per subject.
        at_most: usize,
    },
    /// `(!P W S)`: the `effect` does not occur until the `cause` has, paired per
    /// subject. "A term is not used (`effect`) until it is defined (`cause`)." An
    /// effect whose cause is seen only *later* is a definite violation (used
    /// before defined); an effect whose cause is nowhere in an incomplete trace is
    /// inconclusive (the definition may be out of scope).
    ///
    /// With a [`within`](Pattern::Precedence::within) bound this becomes metric
    /// (`◇[0,N]`): the effect must fall within that distance of the **nearest
    /// preceding** cause, not merely somewhere after it. A disclosure read an hour
    /// before the claim satisfies plain precedence but breaches "within 30 s". A
    /// breach is definite on a complete trace, inconclusive otherwise (a nearer
    /// cause may lie outside the analyzed scope); a pair the bound cannot measure
    /// (a missing coordinate, or a unit mismatch) leaves the metric half
    /// inconclusive while the ordering half still decides.
    Precedence {
        /// The proposition that must come first (the definition).
        cause: Proposition,
        /// The proposition it gates (the use).
        effect: Proposition,
        /// Optional metric bound on the gap to the nearest preceding cause. `None`
        /// is plain precedence (order only).
        within: Option<Metric>,
    },
    /// `[](P -> <>S)`: every `stimulus` is eventually followed by a `response`,
    /// paired per subject. "Every requirement is eventually covered by a test." A
    /// stimulus with no following response is a violation when the trace is
    /// complete, inconclusive when it is not.
    ///
    /// With a [`within`](Pattern::Response::within) bound the response must arrive
    /// within that distance of the stimulus ("a caption within ~2 s of the speech
    /// it transcribes"): it is satisfied when **some** following response falls
    /// within the bound, and a breach (definite when complete) only when responses
    /// follow but all of them arrive too late.
    Response {
        /// The proposition that demands a later response (the requirement).
        stimulus: Proposition,
        /// The proposition that answers it (the test coverage).
        response: Proposition,
        /// Optional metric bound on the gap to the nearest following response.
        /// `None` is plain response (eventual, unbounded).
        within: Option<Metric>,
    },
    /// A sliding-window count: within **any** window of `window` on the trace's
    /// metric axis, `proposition` occurs at most `at_most` times, counted across
    /// subjects. WCAG 2.3.1 "nothing flashes more than three times in any one-second
    /// period" is `window: Milliseconds(1000), at_most: 3`. This shape is outside
    /// Dwyer's occurrence/order catalog but is still a single pass with a bounded
    /// deque. Occurrences without a coordinate in the window's unit cannot be
    /// placed and are skipped.
    WithinWindow {
        /// The proposition whose density is bounded.
        proposition: Proposition,
        /// The window length on the metric axis; its unit selects which coordinates
        /// count.
        window: Metric,
        /// The inclusive maximum occurrences allowed in any such window.
        at_most: usize,
    },
}

/// A pattern together with the scope it is checked in. This is one authored
/// ordering rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// The property to check.
    pub pattern: Pattern,
    /// Where in the trace it must hold.
    pub scope: Scope,
}

impl Check {
    /// A precedence rule (`cause` precedes `effect`) over the whole trace. This is
    /// the define-before-use rule; narrow it with [`within`](Check::within).
    #[must_use]
    pub fn precedence(cause: Proposition, effect: Proposition) -> Self {
        Self {
            pattern: Pattern::Precedence {
                cause,
                effect,
                within: None,
            },
            scope: Scope::Global,
        }
    }

    /// A response rule (every `stimulus` is eventually followed by `response`)
    /// over the whole trace.
    #[must_use]
    pub fn response(stimulus: Proposition, response: Proposition) -> Self {
        Self {
            pattern: Pattern::Response {
                stimulus,
                response,
                within: None,
            },
            scope: Scope::Global,
        }
    }

    /// A sliding-window-count rule (`proposition` occurs at most `at_most` times in
    /// any window of `window`) over the whole trace. The WCAG photosensitivity
    /// check is `Check::within_window(flash, Metric::Milliseconds(1000), 3)`.
    #[must_use]
    pub fn within_window(proposition: Proposition, window: Metric, at_most: usize) -> Self {
        Self {
            pattern: Pattern::WithinWindow {
                proposition,
                window,
                at_most,
            },
            scope: Scope::Global,
        }
    }

    /// An absence rule (`proposition` never occurs) over the whole trace.
    #[must_use]
    pub fn absence(proposition: Proposition) -> Self {
        Self {
            pattern: Pattern::Absence { proposition },
            scope: Scope::Global,
        }
    }

    /// An existence rule (`proposition` occurs at least once) over the whole
    /// trace.
    #[must_use]
    pub fn existence(proposition: Proposition) -> Self {
        Self {
            pattern: Pattern::Existence { proposition },
            scope: Scope::Global,
        }
    }

    /// A bounded-existence rule (`proposition` occurs at most `at_most` times per
    /// subject) over the whole trace.
    #[must_use]
    pub fn bounded_existence(proposition: Proposition, at_most: usize) -> Self {
        Self {
            pattern: Pattern::BoundedExistence {
                proposition,
                at_most,
            },
            scope: Scope::Global,
        }
    }

    /// Restrict the check to a non-global [`Scope`].
    #[must_use]
    pub fn within(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    /// Add a metric bound to a [`Precedence`](Pattern::Precedence) or
    /// [`Response`](Pattern::Response) pattern: the paired observations must fall
    /// within `bound` of each other, not merely in order. A no-op on the occurrence
    /// patterns, which have no gap to bound.
    #[must_use]
    pub fn within_metric(mut self, bound: Metric) -> Self {
        match &mut self.pattern {
            Pattern::Precedence { within, .. } | Pattern::Response { within, .. } => {
                *within = Some(bound);
            }
            Pattern::Absence { .. }
            | Pattern::Existence { .. }
            | Pattern::BoundedExistence { .. }
            | Pattern::WithinWindow { .. } => {}
        }
        self
    }

    /// Evaluate the check against `trace`, returning the definite violations and
    /// the findings left inconclusive by an incomplete trace.
    #[must_use]
    pub fn evaluate(&self, trace: &Trace) -> Report {
        let observations = trace.observations();
        let mut report = Report::default();
        // An absent `After` boundary leaves the scope undefined; every pattern is
        // then vacuously satisfied (nothing to require, not even existence).
        let Some((start, end)) = self.scope.window(observations) else {
            return report;
        };
        let window = &observations[start..end];
        match &self.pattern {
            Pattern::Absence { proposition } => absence(window, proposition, &mut report),
            Pattern::Existence { proposition } => {
                existence(window, proposition, trace.is_complete(), &mut report);
            }
            Pattern::BoundedExistence {
                proposition,
                at_most,
            } => bounded_existence(window, proposition, *at_most, &mut report),
            Pattern::Precedence {
                cause,
                effect,
                within,
            } => {
                precedence(
                    window,
                    cause,
                    effect,
                    *within,
                    trace.is_complete(),
                    &mut report,
                );
            }
            Pattern::Response {
                stimulus,
                response,
                within,
            } => {
                response_pattern(
                    window,
                    stimulus,
                    response,
                    *within,
                    trace.is_complete(),
                    &mut report,
                );
            }
            Pattern::WithinWindow {
                proposition,
                window: span,
                at_most,
            } => within_window(window, proposition, *span, *at_most, &mut report),
        }
        report.finalize();
        report
    }
}

/// One place a [`Check`] did not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The subject the finding is about, or `None` for a subject-less pattern.
    pub subject: Option<Subject>,
    /// The offending occurrence's byte span, or `None` when the finding is that
    /// something *failed to occur* (an [`Existence`](Pattern::Existence) miss has
    /// no occurrence to point at).
    pub span: Option<Range<usize>>,
}

/// The outcome of [`Check::evaluate`]: definite violations, and findings that an
/// incomplete trace left undecided.
///
/// The two are kept separate, like the relationship overlay's
/// [`stale_adr_references`](crate::relationships::stale_adr_references) keeping a
/// stale finding distinct from a malformed-chain one, so a caller can surface a
/// confident finding and a hedged one differently. Both lists are deduplicated
/// and in a stable `(subject, span)` order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Definite violations of the check.
    pub violations: Vec<Violation>,
    /// Findings that cannot be decided because the trace is incomplete: the
    /// required observation may lie outside the analyzed scope.
    pub inconclusive: Vec<Violation>,
}

impl Report {
    /// Whether the check found no definite violation. Inconclusive findings do
    /// not count against a clean report.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    fn sort_dedup(findings: &mut Vec<Violation>) {
        // `Range` is not `Ord`, so sort on an explicit `(subject, start, end)` key,
        // mirroring `stale_adr_references`'s anchor ordering.
        findings.sort_by(|left, right| {
            let span = |violation: &Violation| {
                violation
                    .span
                    .as_ref()
                    .map(|range| (range.start, range.end))
            };
            (left.subject.clone(), span(left)).cmp(&(right.subject.clone(), span(right)))
        });
        findings.dedup();
    }

    fn finalize(&mut self) {
        Self::sort_dedup(&mut self.violations);
        Self::sort_dedup(&mut self.inconclusive);
    }
}

/// The subject key a pattern pairs on. `None` is itself a key, so subject-less
/// observations pair only with each other.
type Key = Option<Subject>;

fn key_of(observation: &Observation) -> Key {
    observation.subject.clone()
}

fn absence(window: &[Observation], proposition: &Proposition, report: &mut Report) {
    for observation in window {
        if &observation.proposition == proposition {
            report.violations.push(Violation {
                subject: key_of(observation),
                span: Some(observation.span.clone()),
            });
        }
    }
}

fn existence(
    window: &[Observation],
    proposition: &Proposition,
    complete: bool,
    report: &mut Report,
) {
    if window
        .iter()
        .any(|observation| &observation.proposition == proposition)
    {
        return;
    }
    let missing = Violation {
        subject: None,
        span: None,
    };
    if complete {
        report.violations.push(missing);
    } else {
        report.inconclusive.push(missing);
    }
}

fn bounded_existence(
    window: &[Observation],
    proposition: &Proposition,
    at_most: usize,
    report: &mut Report,
) {
    let mut seen: BTreeMap<Key, usize> = BTreeMap::new();
    for observation in window {
        if &observation.proposition != proposition {
            continue;
        }
        let count = seen.entry(key_of(observation)).or_insert(0);
        *count += 1;
        if *count > at_most {
            report.violations.push(Violation {
                subject: key_of(observation),
                span: Some(observation.span.clone()),
            });
        }
    }
}

/// Whether a measured gap between two coordinates satisfies a metric bound.
enum MetricOutcome {
    /// Both coordinates are present and in the bound's unit, and the gap fits.
    Within,
    /// Both are present and in the bound's unit, and the gap exceeds the bound.
    Breached,
    /// The gap cannot be measured: a coordinate is missing, or in a different unit.
    Unmeasurable,
}

/// Measure the forward gap from `earlier` to `later` against `bound`. All three
/// must share a unit for the gap to mean anything.
fn measure(earlier: Option<Metric>, later: Option<Metric>, bound: Metric) -> MetricOutcome {
    match (earlier, later) {
        (Some(from), Some(to)) if from.same_unit(bound) && to.same_unit(bound) => {
            match to.gap_from(from) {
                Some(gap) if gap <= bound.ticks() => MetricOutcome::Within,
                Some(_) => MetricOutcome::Breached,
                None => MetricOutcome::Unmeasurable,
            }
        }
        _ => MetricOutcome::Unmeasurable,
    }
}

fn precedence(
    window: &[Observation],
    cause: &Proposition,
    effect: &Proposition,
    within: Option<Metric>,
    complete: bool,
    report: &mut Report,
) {
    // Subjects whose cause occurs *anywhere* in the window. An effect whose cause
    // is present but not yet seen is "used before defined" (a definite violation);
    // one whose cause is absent entirely is only definite when the trace is
    // complete, else the definition may be out of scope.
    let causes_present: BTreeSet<Key> = window
        .iter()
        .filter(|observation| &observation.proposition == cause)
        .map(key_of)
        .collect();
    // Per subject: the coordinate of the nearest preceding cause that carried one
    // (the largest coordinate, since trace order approximates coordinate order),
    // and whether any preceding cause lacked a coordinate. Both feed the metric
    // bound; `contains_key` alone answers the clock-free "did a cause precede".
    let mut nearest_cause: BTreeMap<Key, Option<Metric>> = BTreeMap::new();
    let mut cause_without_coordinate: BTreeSet<Key> = BTreeSet::new();
    for observation in window {
        if &observation.proposition == cause {
            let key = key_of(observation);
            if let Some(at) = observation.at {
                nearest_cause.insert(key, Some(at));
            } else {
                cause_without_coordinate.insert(key.clone());
                nearest_cause.entry(key).or_insert(None);
            }
        } else if &observation.proposition == effect {
            let key = key_of(observation);
            let finding = Violation {
                subject: key.clone(),
                span: Some(observation.span.clone()),
            };
            let Some(&nearest) = nearest_cause.get(&key) else {
                // No cause precedes this effect: used before defined, or undefined.
                if complete || causes_present.contains(&key) {
                    report.violations.push(finding);
                } else {
                    report.inconclusive.push(finding);
                }
                continue;
            };
            // A cause precedes, so plain precedence holds; apply any metric bound.
            let Some(bound) = within else { continue };
            match measure(nearest, observation.at, bound) {
                MetricOutcome::Within => {}
                MetricOutcome::Breached if complete && !cause_without_coordinate.contains(&key) => {
                    report.violations.push(finding);
                }
                MetricOutcome::Breached | MetricOutcome::Unmeasurable => {
                    report.inconclusive.push(finding);
                }
            }
        }
    }
}

fn response_pattern(
    window: &[Observation],
    stimulus: &Proposition,
    response: &Proposition,
    within: Option<Metric>,
    complete: bool,
    report: &mut Report,
) {
    // Per subject, every response's (index, coordinate), in trace order.
    let mut responses: BTreeMap<Key, Vec<(usize, Option<Metric>)>> = BTreeMap::new();
    for (index, observation) in window.iter().enumerate() {
        if &observation.proposition == response {
            responses
                .entry(key_of(observation))
                .or_default()
                .push((index, observation.at));
        }
    }
    for (index, observation) in window.iter().enumerate() {
        if &observation.proposition != stimulus {
            continue;
        }
        let key = key_of(observation);
        let finding = Violation {
            subject: key.clone(),
            span: Some(observation.span.clone()),
        };
        let following: Vec<Option<Metric>> = responses
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|(response_index, _)| *response_index > index)
            .map(|(_, at)| *at)
            .collect();
        if following.is_empty() {
            // Never answered.
            if complete {
                report.violations.push(finding);
            } else {
                report.inconclusive.push(finding);
            }
            continue;
        }
        let Some(bound) = within else { continue };
        // Answered iff *some* following response falls within the bound. If none
        // does but one could not be measured, hedge; if all are measured and late,
        // it is a definite breach on a complete trace.
        let mut unmeasurable = false;
        let mut within_bound = false;
        for response_at in following {
            match measure(observation.at, response_at, bound) {
                MetricOutcome::Within => {
                    within_bound = true;
                    break;
                }
                MetricOutcome::Unmeasurable => unmeasurable = true,
                MetricOutcome::Breached => {}
            }
        }
        if within_bound {
            continue;
        }
        if complete && !unmeasurable {
            report.violations.push(finding);
        } else {
            report.inconclusive.push(finding);
        }
    }
}

fn within_window(
    window: &[Observation],
    proposition: &Proposition,
    span: Metric,
    at_most: usize,
    report: &mut Report,
) {
    // Coordinates of recent in-unit occurrences still inside the sliding window.
    //
    // The window is inclusive of both endpoints: `> span.ticks()` evicts only fronts
    // *strictly* farther back, so occurrences exactly `window` apart both count,
    // matching WCAG's "any one-second period".
    //
    // Precondition: occurrences arrive in non-decreasing coordinate order (the
    // trace-order contract; for audio, enforced by the transcript's non-decreasing
    // cue starts). `saturating_sub` means an out-of-order coordinate under-evicts
    // rather than errors, so a hand-built trace must keep its coordinates ordered.
    //
    // Unlike precedence/response, a window breach is *always* definite regardless of
    // completeness: extending the trace only adds occurrences, so a breach seen in a
    // slice still holds in the whole. Occurrences without an in-unit coordinate
    // cannot be placed and are skipped.
    let mut recent: VecDeque<u64> = VecDeque::new();
    for observation in window {
        if &observation.proposition != proposition {
            continue;
        }
        let Some(at) = observation.at else { continue };
        if !at.same_unit(span) {
            continue;
        }
        let ticks = at.ticks();
        while recent
            .front()
            .is_some_and(|&front| ticks.saturating_sub(front) > span.ticks())
        {
            recent.pop_front();
        }
        recent.push_back(ticks);
        if recent.len() > at_most {
            report.violations.push(Violation {
                subject: key_of(observation),
                span: Some(observation.span.clone()),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, Observation, Pattern, Proposition, Scope, Subject, Trace};

    fn prop(id: &'static str) -> Proposition {
        Proposition::new(id)
    }

    fn subj(key: &str) -> Subject {
        Subject::new(key)
    }

    fn define(subject: &str, span: std::ops::Range<usize>) -> Observation {
        Observation::subject(prop("define"), subj(subject), span)
    }

    fn use_(subject: &str, span: std::ops::Range<usize>) -> Observation {
        Observation::subject(prop("use"), subj(subject), span)
    }

    #[test]
    fn precedence_is_clean_when_cause_precedes_effect() {
        let trace = Trace::ordered(vec![define("FFT", 0..5), use_("FFT", 10..13)]).complete(true);
        let report = Check::precedence(prop("define"), prop("use")).evaluate(&trace);
        assert!(report.is_clean());
        assert!(report.inconclusive.is_empty());
    }

    #[test]
    fn precedence_flags_use_before_definition_as_definite() {
        // Defined later in the same (complete) trace: used before defined.
        let trace = Trace::ordered(vec![use_("FFT", 0..3), define("FFT", 10..15)]).complete(true);
        let report = Check::precedence(prop("define"), prop("use")).evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].span, Some(0..3));
        assert_eq!(report.violations[0].subject, Some(subj("FFT")));
        assert!(report.inconclusive.is_empty());
    }

    #[test]
    fn precedence_pairs_per_subject() {
        // DFT is defined before use; FFT is not. Only FFT is flagged.
        let trace = Trace::ordered(vec![
            define("DFT", 0..5),
            use_("DFT", 6..9),
            use_("FFT", 10..13),
            define("FFT", 20..25),
        ])
        .complete(true);
        let report = Check::precedence(prop("define"), prop("use")).evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].subject, Some(subj("FFT")));
    }

    #[test]
    fn precedence_is_inconclusive_when_cause_absent_and_trace_incomplete() {
        // Used, never defined, and we might not have the whole document.
        let trace = Trace::ordered(vec![use_("FFT", 0..3)]).complete(false);
        let report = Check::precedence(prop("define"), prop("use")).evaluate(&trace);
        assert!(report.violations.is_empty());
        assert_eq!(report.inconclusive.len(), 1);
        assert_eq!(report.inconclusive[0].subject, Some(subj("FFT")));
    }

    #[test]
    fn precedence_is_definite_when_cause_absent_but_trace_complete() {
        // Used, never defined, and we have the whole document: a real finding.
        let trace = Trace::ordered(vec![use_("FFT", 0..3)]).complete(true);
        let report = Check::precedence(prop("define"), prop("use")).evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert!(report.inconclusive.is_empty());
    }

    #[test]
    fn precedence_scope_after_boundary_ignores_earlier_uses() {
        // The boundary marks the start of the Definitions section. A "use" in the
        // preamble before it is out of scope and ignored; inside the scope the
        // definition precedes the use, so the check is clean.
        let trace = Trace::ordered(vec![
            use_("Term", 0..4),                                // preamble, out of scope
            Observation::anonymous(prop("definitions"), 5..7), // boundary: section start
            define("Term", 8..12),                             // in scope
            use_("Term", 13..17),                              // in scope, defined earlier
        ])
        .complete(true);
        let report = Check::precedence(prop("define"), prop("use"))
            .within(Scope::After(prop("definitions")))
            .evaluate(&trace);
        assert!(report.is_clean());
    }

    #[test]
    fn response_flags_unanswered_stimulus_when_complete() {
        let trace = Trace::ordered(vec![
            Observation::subject(prop("requirement"), subj("R1"), 0..4),
            Observation::subject(prop("covered-by-test"), subj("R1"), 5..9),
            Observation::subject(prop("requirement"), subj("R2"), 10..14),
        ])
        .complete(true);
        let report = Check::response(prop("requirement"), prop("covered-by-test")).evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].subject, Some(subj("R2")));
    }

    #[test]
    fn response_unanswered_is_inconclusive_when_incomplete() {
        let trace = Trace::ordered(vec![Observation::subject(
            prop("requirement"),
            subj("R2"),
            0..4,
        )])
        .complete(false);
        let report = Check::response(prop("requirement"), prop("covered-by-test")).evaluate(&trace);
        assert!(report.violations.is_empty());
        assert_eq!(report.inconclusive.len(), 1);
    }

    #[test]
    fn absence_flags_every_occurrence() {
        let trace = Trace::ordered(vec![
            Observation::anonymous(prop("todo"), 0..4),
            Observation::anonymous(prop("todo"), 10..14),
        ]);
        let report = Check::absence(prop("todo")).evaluate(&trace);
        assert_eq!(report.violations.len(), 2);
    }

    #[test]
    fn absence_scoped_after_publish_boundary() {
        // A TODO before the "published" marker is fine; one after it is not.
        let trace = Trace::ordered(vec![
            Observation::anonymous(prop("todo"), 0..4),
            Observation::anonymous(prop("published"), 5..7),
            Observation::anonymous(prop("todo"), 8..12),
        ]);
        let report = Check::absence(prop("todo"))
            .within(Scope::After(prop("published")))
            .evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].span, Some(8..12));
    }

    #[test]
    fn existence_miss_is_violation_when_complete_inconclusive_otherwise() {
        let empty = Trace::ordered(vec![Observation::anonymous(prop("other"), 0..4)]);
        let complete =
            Check::existence(prop("license-footer")).evaluate(&empty.clone().complete(true));
        assert_eq!(complete.violations.len(), 1);
        assert!(complete.violations[0].span.is_none());

        let incomplete = Check::existence(prop("license-footer")).evaluate(&empty.complete(false));
        assert!(incomplete.violations.is_empty());
        assert_eq!(incomplete.inconclusive.len(), 1);
    }

    #[test]
    fn bounded_existence_flags_reexpansion_per_subject() {
        // An acronym may be expanded at most once; the second expansion is noise.
        let trace = Trace::ordered(vec![
            Observation::subject(prop("expansion"), subj("FFT"), 0..20),
            Observation::subject(prop("expansion"), subj("DFT"), 25..45),
            Observation::subject(prop("expansion"), subj("FFT"), 50..70),
        ]);
        let report = Check::bounded_existence(prop("expansion"), 1).evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].subject, Some(subj("FFT")));
        assert_eq!(report.violations[0].span, Some(50..70));
    }

    #[test]
    fn scope_before_without_boundary_is_whole_trace() {
        let trace = Trace::ordered(vec![Observation::anonymous(prop("todo"), 0..4)]);
        let report = Check::absence(prop("todo"))
            .within(Scope::Before(prop("never-appears")))
            .evaluate(&trace);
        assert_eq!(report.violations.len(), 1);
    }

    #[test]
    fn scope_after_without_boundary_is_vacuously_satisfied() {
        // An absent `After` boundary leaves the scope undefined: every pattern is
        // vacuously satisfied, including existence (there is no scope in which the
        // required occurrence could be missing).
        let trace = Trace::ordered(vec![Observation::anonymous(prop("todo"), 0..4)]).complete(true);
        assert!(
            Check::absence(prop("todo"))
                .within(Scope::After(prop("never-appears")))
                .evaluate(&trace)
                .is_clean()
        );
        let existence = Check::existence(prop("license-footer"))
            .within(Scope::After(prop("never-appears")))
            .evaluate(&trace);
        assert!(existence.is_clean());
        assert!(existence.inconclusive.is_empty());
    }

    #[test]
    fn pattern_variants_are_namespaced_distinctly() {
        // A mistyped proposition silently fails to match rather than erroring,
        // mirroring the open EdgeKind vocabulary.
        let trace = Trace::ordered(vec![define("FFT", 0..5), use_("FFT", 6..9)]).complete(true);
        let report = Check {
            pattern: Pattern::Precedence {
                cause: prop("defNE"),
                effect: prop("use"),
                within: None,
            },
            scope: Scope::Global,
        }
        .evaluate(&trace);
        // No "defNE" ever occurs, so the use is unmatched: a definite finding.
        assert_eq!(report.violations.len(), 1);
    }

    use super::Metric;

    fn at(observation: Observation, millis: u64) -> Observation {
        observation.at(Metric::Milliseconds(millis))
    }

    #[test]
    fn from_seconds_rounds_to_milliseconds_and_rejects_bad_values() {
        assert_eq!(Metric::from_seconds(1.5), Some(Metric::Milliseconds(1500)));
        assert_eq!(Metric::from_seconds(0.0), Some(Metric::Milliseconds(0)));
        // Rounds to the nearest millisecond.
        assert_eq!(Metric::from_seconds(0.0004), Some(Metric::Milliseconds(0)));
        assert_eq!(Metric::from_seconds(0.0006), Some(Metric::Milliseconds(1)));
        assert_eq!(Metric::from_seconds(-1.0), None);
        assert_eq!(Metric::from_seconds(f64::NAN), None);
        assert_eq!(Metric::from_seconds(f64::INFINITY), None);
    }

    #[test]
    fn precedence_within_bound_is_clean_breach_is_definite_when_complete() {
        let rule = Check::precedence(prop("define"), prop("use"))
            .within_metric(Metric::Milliseconds(30_000));
        // Defined 10s before use: within 30s, clean.
        let near = Trace::ordered(vec![
            at(define("FFT", 0..5), 1_000),
            at(use_("FFT", 10..13), 11_000),
        ])
        .complete(true);
        assert!(rule.evaluate(&near).is_clean());

        // Defined 40s before use: order holds, but the 30s bound is breached.
        let far = Trace::ordered(vec![
            at(define("FFT", 0..5), 1_000),
            at(use_("FFT", 10..13), 41_000),
        ])
        .complete(true);
        let report = rule.evaluate(&far);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].span, Some(10..13));
        assert!(report.inconclusive.is_empty());
    }

    #[test]
    fn precedence_breach_is_inconclusive_when_trace_incomplete() {
        // The nearest disclaimer we captured is too far, but an earlier (nearer)
        // one may lie outside the analyzed slice: hedge rather than false-positive.
        let rule = Check::precedence(prop("disclaimer"), prop("claim"))
            .within_metric(Metric::Milliseconds(30_000));
        let trace = Trace::ordered(vec![
            at(Observation::anonymous(prop("disclaimer"), 0..5), 1_000),
            at(Observation::anonymous(prop("claim"), 10..13), 41_000),
        ])
        .complete(false);
        let report = rule.evaluate(&trace);
        assert!(report.violations.is_empty());
        assert_eq!(report.inconclusive.len(), 1);
    }

    #[test]
    fn precedence_bound_is_inconclusive_when_a_coordinate_is_missing() {
        // Order holds (define precedes use), but the use carries no timecode, so the
        // bound cannot be measured: inconclusive, not a false breach.
        let rule = Check::precedence(prop("define"), prop("use"))
            .within_metric(Metric::Milliseconds(1_000));
        let trace =
            Trace::ordered(vec![at(define("FFT", 0..5), 0), use_("FFT", 10..13)]).complete(true);
        let report = rule.evaluate(&trace);
        assert!(report.violations.is_empty());
        assert_eq!(report.inconclusive.len(), 1);
    }

    #[test]
    fn precedence_within_bound_measures_byte_distance() {
        // The Bytes axis: a disclosure must sit within N characters of the claim.
        // Exercises a unit other than milliseconds end to end.
        let rule =
            Check::precedence(prop("disclosure"), prop("claim")).within_metric(Metric::Bytes(50));
        let near = Trace::ordered(vec![
            Observation::anonymous(prop("disclosure"), 0..10).at(Metric::Bytes(0)),
            Observation::anonymous(prop("claim"), 40..50).at(Metric::Bytes(40)),
        ])
        .complete(true);
        assert!(rule.evaluate(&near).is_clean());

        let far = Trace::ordered(vec![
            Observation::anonymous(prop("disclosure"), 0..10).at(Metric::Bytes(0)),
            Observation::anonymous(prop("claim"), 400..410).at(Metric::Bytes(400)),
        ])
        .complete(true);
        assert_eq!(rule.evaluate(&far).violations.len(), 1);
    }

    #[test]
    fn precedence_bound_unit_mismatch_is_inconclusive() {
        // A byte-distance bound against a millisecond coordinate measures nothing.
        let rule = Check::precedence(prop("define"), prop("use")).within_metric(Metric::Bytes(100));
        let trace = Trace::ordered(vec![
            at(define("FFT", 0..5), 0),
            at(use_("FFT", 10..13), 500),
        ])
        .complete(true);
        let report = rule.evaluate(&trace);
        assert!(report.violations.is_empty());
        assert_eq!(report.inconclusive.len(), 1);
    }

    #[test]
    fn precedence_without_bound_ignores_coordinates() {
        // A plain precedence rule is unaffected by how far apart the pair sits.
        let rule = Check::precedence(prop("define"), prop("use"));
        let trace = Trace::ordered(vec![
            at(define("FFT", 0..5), 0),
            at(use_("FFT", 10..13), 9_999_999),
        ])
        .complete(true);
        assert!(rule.evaluate(&trace).is_clean());
    }

    #[test]
    fn response_within_bound_breach_when_answer_is_too_late() {
        let rule = Check::response(prop("speech"), prop("caption"))
            .within_metric(Metric::Milliseconds(2_000));
        // Caption 1s after speech: within 2s, clean.
        let prompt = Trace::ordered(vec![
            at(
                Observation::subject(prop("speech"), subj("L1"), 0..4),
                1_000,
            ),
            at(
                Observation::subject(prop("caption"), subj("L1"), 5..9),
                2_000,
            ),
        ])
        .complete(true);
        assert!(rule.evaluate(&prompt).is_clean());

        // Caption 5s after speech: a following response exists but too late.
        let late = Trace::ordered(vec![
            at(
                Observation::subject(prop("speech"), subj("L1"), 0..4),
                1_000,
            ),
            at(
                Observation::subject(prop("caption"), subj("L1"), 5..9),
                6_000,
            ),
        ])
        .complete(true);
        let report = rule.evaluate(&late);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].subject, Some(subj("L1")));
    }

    #[test]
    fn within_window_flags_the_fourth_flash_in_one_second() {
        // WCAG 2.3.1: no more than three flashes in any one-second window.
        let flash = prop("flash");
        let rule = Check::within_window(flash.clone(), Metric::Milliseconds(1_000), 3);

        // Four flashes inside 900ms: the fourth tips the window over three.
        let bad = Trace::ordered(vec![
            at(Observation::anonymous(flash.clone(), 0..1), 0),
            at(Observation::anonymous(flash.clone(), 1..2), 300),
            at(Observation::anonymous(flash.clone(), 2..3), 600),
            at(Observation::anonymous(flash.clone(), 3..4), 900),
        ]);
        let report = rule.evaluate(&bad);
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].span, Some(3..4));

        // The same four flashes spread so no one-second window holds four: clean.
        let ok = Trace::ordered(vec![
            at(Observation::anonymous(flash.clone(), 0..1), 0),
            at(Observation::anonymous(flash.clone(), 1..2), 400),
            at(Observation::anonymous(flash.clone(), 2..3), 800),
            at(Observation::anonymous(flash, 3..4), 1_200),
        ]);
        assert!(rule.evaluate(&ok).is_clean());
    }

    #[test]
    fn within_metric_is_a_no_op_on_occurrence_patterns() {
        // There is no gap to bound on an absence rule; the builder leaves it alone.
        let rule = Check::absence(prop("todo")).within_metric(Metric::Milliseconds(1_000));
        assert_eq!(
            rule.pattern,
            Pattern::Absence {
                proposition: prop("todo")
            }
        );
    }
}
