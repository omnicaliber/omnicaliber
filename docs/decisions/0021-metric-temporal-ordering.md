---
status: accepted
date: 2026-12-03
visibility: public
---

# 0021: Add metric/bounded-time (MTL) to the ordering-rule family

## Context

[ADR 0018](0018-ordering-rules.md) shipped the ordering-rule family as named
Dwyer patterns over a linear trace, and explicitly **deferred** metric temporal
logic, "within N seconds / three flashes per second", because it needs a real
clock the extraction layer did not yet emit. The
temporal/ordering research promoted
MTL from indefinitely-deferred to "the first increment after the text pattern
family" on the strength of the timed-media compliance cases (§7): a disclosure
must fall *within* a bounded window of the claim it gates (PSLRA/FTC), a caption
within ~2 s of its speech (FCC §79.1 ≤100 ms), nothing flashing more than three
times per second (WCAG 2.3.1). The clock now exists: `audio::Cue { start, end }`
carries per-cue timecodes. This ADR settles the metric increment and answers the
four open questions the research left for the follow-on (§9): the metric unit,
the time representation, how a bound composes with `Scope`, and (for Tier 3) the
multi-track shape.

The metric layer is not a new engine. "Within N" is the bounded-eventually
operator `◇[0,N]` of metric temporal logic; over a finite, fully known timed
trace, monitoring it is the same single linear pass as the clock-free half, with
a delta comparison added. The load-bearing cost argument of ADR 0018 (a document
*is* the model; no state-space exploration) carries over unchanged, confirmed
against the online-MTL monitoring literature, where a bounded MTL formula over a
bounded timed word is decided in one pass.

## Options

The binding decision is how a time/distance coordinate is **represented**, since
the ordering types derive `Eq`/`Ord`/`Hash` and are compared in findings:

1. **`f64` seconds coordinate**, matching `Cue`. Simplest mapping from the
   provider, but `f64` is not `Eq`, so it forces an API break on `Observation`
   and `Trace`, and reintroduces NaN and float-ordering footguns on the hot path.
2. **Rational coordinate** (`num/den`), as FFmpeg's `AVRational` time_base does.
   Exact, and genuinely needed for frame-accurate video (NTSC `30000/1001`,
   drop-frame), but heavy for a linter whose only metric question is a threshold
   comparison, and premature while no video extractor exists.
3. **Integer ticks in a unit-tagged coordinate (chosen).** One `u64` magnitude
   per observation, its variant naming the unit (milliseconds, bytes, frames).
   Milliseconds comfortably resolve the strictest target (FCC's 100 ms);
   WebVTT/SRT (integer milliseconds) and the `dt`-discretization that float MTL
   libraries such as py-metric-temporal-logic apply are the precedent. Preserves
   `Eq`/`Ord`/`Hash`, keeps comparisons a total order, and confines the one float
   (a provider's seconds) to a single rounding at trace-build time.

## Decision

Adopt option 3, and extend the existing patterns rather than grow a parallel
system. The authored surface stays named patterns, never raw MTL.

- **A unit-tagged integer coordinate.** `Metric` is an enum whose variant *is*
  the unit (`Milliseconds(u64)`, `Bytes(u64)`, `Frames(u64)`), carried as an
  optional `Observation::at`. Untimed documents set no coordinate and behave
  exactly as before. This answers the research's "seconds vs frames vs
  characters": **all three**, as distinct physical axes that must never be
  compared. A bound and a coordinate measure a gap only when they share a unit; a
  mismatch silently fails to apply, mirroring the open `Proposition`/`EdgeKind`
  vocabulary where a mistyped token fails to match rather than erroring.
  `Metric::from_seconds` is the sole place a provider `f64` is rounded to ticks.
- **Integer ticks, not float or rational.** This is the representation answer.
  Rational is reserved for the seconds↔frames conversion video will need and is
  not built. The `Bytes` unit realizes the "within N characters" axis for prose
  (an FTC proximity-of-disclosure rule, order *and* nearness), though this
  increment ships no prose worked example for it.
- **A metric bound on the order patterns.** `Precedence` and `Response` gain
  `within: Option<Metric>`. With it, Precedence measures the gap to the **nearest
  preceding** cause (`◇[0,N]`: a disclosure an hour early satisfies order but
  breaches "within 30 s"); Response measures whether **some following** response
  falls within the bound (a caption within 2 s of speech). `None` is the
  unchanged clock-free pattern.
- **A metric-only sliding-window pattern (Tier 2).** `WithinWindow { proposition, window, at_most }` flags more than `at_most` occurrences in any window of
  `window` on the metric axis (WCAG 2.3.1 is `Milliseconds(1000), 3`). A single
  pass with a bounded deque; a shape outside Dwyer's catalog but within the same
  linear cost.
- **A bound composes orthogonally with `Scope`.** `Scope` selects *which index
  window* of the trace the pattern runs over; the metric bound then constrains
  *how far apart* the paired observations sit *by coordinate*. They do not
  interact: "after the Definitions section, the disclaimer must precede **and** be
  within 30 s of the claim" is a scope and a bound applied independently.
- **The three-valued monitorability discipline extends to the clock.** ADR 0018's
  "completeness carried, not assumed" is the good-prefix / bad-prefix /
  inconclusive verdict every online MTL monitor uses. The metric layer obeys it:
  a measured breach is a *definite* violation on a complete trace but
  *inconclusive* on an incomplete one (a nearer cause may lie outside the analyzed
  slice), and a pair the bound cannot measure (a missing coordinate, a unit
  mismatch) is *inconclusive* while the clock-free ordering half still decides.
- **The trace is still supplied by the extractor, not derived in the engine.**
  `src/ordering.rs` depends only on `std` and the crate's own types and never
  reaches back into audio. The `Cue`→coordinate bridge is `audio::timed_observations`,
  which attaches each classified span's earliest overlapping cue start as a
  `Milliseconds` coordinate.

## How this differs from general MTL tooling, and why

The implementation was compared against the open-source metric-temporal-logic
monitors (Reelay, py-metric-temporal-logic, sequential-network and automaton-based
online monitors, and the MonPoly/STL lineage). We deliberately diverge from them
on five points; each divergence is a narrowing justified by the linter setting,
not a disagreement with the theory.

- **Named pattern catalog, not a formula language.** General MTL tools expose the
  logic itself: you write or parse a formula like `F[0,2](a -> b)` with arbitrary
  operators and nesting. We expose a fixed, named catalog (`Precedence`,
  `Response`, `WithinWindow`) with an optional `within` field, and no parser or raw
  operators at all. *Why:* the Dwyer result ADR 0018 rests on (raw temporal logic
  is the usability problem the patterns exist to solve) applies with full force to
  a linter whose rule authors are not logicians.
- **Upper-bound `[0, N]` only, not arbitrary `[lo, hi]` intervals.** Every general
  monitor supports a two-sided bound on every operator (py-metric-temporal-logic's
  `F[lo, hi]`). We ship only the single upper bound, on two patterns. *Why:* "within
  N" is the compliance shape the §7 cases actually need; the two-sided interval and
  the symmetric minimum-distance form stay behind a concrete use case, the same
  "legible end of the curve" discipline that caps `Scope` at one boundary.
- **Multiple incomparable unit-tagged axes, not one real-valued time domain.**
  General monitors reason over a single time domain (the reals, or one fixed
  discrete clock). We carry several *incomparable* units at once (milliseconds,
  bytes, frames) tagged per coordinate, and a cross-unit comparison silently fails
  to apply rather than being rejected. *Why:* OmniCaliber runs one engine over
  heterogeneous artifacts (audio seconds, prose reading-distance, video frames),
  and a provider/extractor that emits the wrong unit should degrade to clock-free
  ordering, not abort the lint, the same open-vocabulary stance as a mistyped
  `Proposition`.
- **Inconclusive means "scope/measurement gap", not "the future is unseen".**
  General online monitors emit *unknown* because the trace is a prefix still being
  extended in time. Our three-valued verdict carries the same three values but for
  a different reason: a linter sees the whole finite artifact at once, so its
  uncertainty is about an incomplete analyzed *scope* (a truncated snapshot) or a
  *missing / unit-mismatched coordinate*, never about an unobserved future. *Why:*
  the setting is static whole-artifact verification, not streaming.
- **A direct single pass, not interval-sets or an automaton.** Reelay maintains
  interval-set representations and the sequential-network monitors compile formulae
  to automata, because they must support arbitrary operators and online updates. We
  need only the named patterns over a known finite trace, so a set/map/deque single
  pass suffices, the cost argument of ADR 0018. The corollary is that **coordinates
  are point-valued**, so duration properties (minimum legible on-screen time) that
  need Reelay-style *interval*-valued signals are explicitly deferred.

## Consequences

- `Observation` gains a public `at: Option<Metric>` (and an `at(..)` builder);
  the three-argument constructors are unchanged, so existing call sites and the
  untimed worked examples compile as-is. `Pattern::Precedence`/`Response` gain a
  `within` field (both `#[non_exhaustive]`), and `Pattern::WithinWindow` is a new
  variant. `Check::within_metric` and `Check::within_window` are the builders;
  `within_metric` is a no-op on the occurrence patterns, which have no gap to
  bound. All types keep `Eq`/`Ord`/`Hash`.
- **Still not wired into the pipeline or finding model**, exactly as ADR 0018
  left it: the module returns a `Report` of `Violation`s, and turning a parsed
  transcript into a classified, timed trace (the `audio::timed_observations`
  input) remains the extractor's deferred job. The worked examples build the
  trace in `tests/ordering.rs`.
- **Comparison against open-source MTL monitors informed, and validated, the
  shape.** The three-valued verdict is standard (Bauer/Leucker/Schallhart; the
  Maler/Ničković survey); integer/discretized time matches py-metric-temporal-logic's
  `dt` and the WebVTT/FFmpeg precedent; point-valued coordinates match
  py-metric-temporal-logic's `(time, value)` series. Reelay's interval-set
  representation is the posture the deferred interval work (below) will need.
- **Deferred, each on a concrete trigger.**
  - *Frames / video / cross-track (Tier 3).* The `Frames` unit and a rational
    frame rate for seconds↔frames conversion wait for a video extractor
    (per-frame OCR + scene cuts). The cross-track cases ("super visible *while*
    the claim is spoken", FDA dual-modality) need a multi-track container and a
    cross-track quantifier on a shared clock, a genuinely new shape, out of
    scope here.
  - *Minimum legible duration* ("super on screen ≥ M s") needs **interval-valued**
    coordinates (a start and an end per observation, Reelay-style), not the
    point coordinate shipped here; it lands with the interval work, mostly
    cross-track.
  - *The full `[lo, hi]` bound and its symmetric minimum-distance form*
    (`[N, ∞)`: "re-expand an acronym only if its last use was more than N
    characters ago"). This increment ships the upper-bound `within` (`[0, N]`),
    the common compliance shape; the two-sided interval and the lower bound are a
    clean generalization kept behind a use case, consistent with the "legible end
    of the usability curve" discipline that also caps `Scope` at one boundary.
- **This supersedes the MTL-deferral consequence of [ADR 0018](0018-ordering-rules.md).**
  Every other decision of ADR 0018 (named patterns, linear sweep, single-boundary
  scope, completeness, overlay reuse, deferred dominance) stands unchanged; the
  metric layer is more fields on the same `Check`.
