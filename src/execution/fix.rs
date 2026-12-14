//! Deterministic fix application (ADR 0019). Pure span-edit machinery: tier
//! gating, overlap resolution, and end-to-start application, plus a convergence
//! guard for the fixed-point loop. Re-running rules to produce the next pass's
//! findings is the caller's job; this module owns one pass and the stop rule, so
//! the algorithm is unit-testable without a worker host.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::Range;

/// Risk tier for a proposed source edit, independent of worker serialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixSafety {
    /// Suitable for automatic application by default.
    Safe,
    /// Requires the caller to opt into unsafe fixes.
    Unsafe,
    /// Display only; never applied automatically.
    Display,
}

/// One machine-applicable edit: replace the original source bytes in `span` with
/// `replacement`. Offsets are source bytes on the analyzed snapshot, never
/// decoded or normalized prose indices. An empty `replacement` is a deletion; a
/// zero-width span is an insertion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// Half-open UTF-8 source byte range to replace.
    pub span: Range<usize>,
    /// Replacement text for the span.
    pub replacement: String,
}

/// A proposed remedy for a finding: a safety tier and the ordered edits that
/// realize it. A fix is atomic (all its edits apply together or none do), so
/// its edits must not overlap one another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    /// Risk tier gating whether the fix is applied automatically.
    pub safety: FixSafety,
    /// Edits that together realize the fix; must not overlap each other.
    pub edits: Vec<Edit>,
}

/// Highest safety tier a run will apply. `display` is never a request: it names
/// the tier that is shown but never applied, so the gate tops out at `unsafe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Apply only `safe` fixes (the default).
    Safe,
    /// Apply `safe` and `unsafe` fixes.
    Unsafe,
}

impl Tier {
    /// Whether a fix at `safety` is applied when this tier is requested. `display`
    /// is never applied; `safe` is always in; `unsafe` only under [`Tier::Unsafe`].
    #[must_use]
    pub fn admits(self, safety: FixSafety) -> bool {
        match safety {
            FixSafety::Safe => true,
            FixSafety::Unsafe => self == Self::Unsafe,
            FixSafety::Display => false,
        }
    }
}

/// Result of applying one pass of fixes to a source string.
#[derive(Debug, PartialEq, Eq)]
pub struct Pass {
    /// Source after the pass's accepted edits were applied.
    pub output: String,
    /// Fixes whose edits were applied this pass.
    pub applied: usize,
    /// Fixes deferred because an edit conflicted with one already accepted; they
    /// are retried on the next pass, once the accepted edit has re-shaped the text.
    pub deferred: usize,
}

/// Two half-open ranges overlap when each starts before the other ends. Adjacent
/// ranges and distinct zero-width insertions at the same point do not overlap.
fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// A fix is applicable when every edit lies on source character boundaries, is
/// well-formed (`start <= end <= len`), and no two of its own edits overlap.
fn applicable(fix: &Fix, source: &str) -> bool {
    let bounded = fix.edits.iter().all(|edit| {
        edit.span.start <= edit.span.end
            && edit.span.end <= source.len()
            && source.is_char_boundary(edit.span.start)
            && source.is_char_boundary(edit.span.end)
    });
    if !bounded {
        return false;
    }
    let mut spans: Vec<&Range<usize>> = fix.edits.iter().map(|edit| &edit.span).collect();
    spans.sort_by_key(|span| (span.start, span.end));
    spans.windows(2).all(|pair| !overlaps(pair[0], pair[1]))
}

/// Apply one pass of fixes to `source` at the requested tier.
///
/// Fixes are considered in source order (lowest first edit wins a conflict, as
/// textlint keeps the nearest). A fix whose edits do not touch any already
/// accepted span is accepted; one that does is deferred for the next pass.
/// Accepted edits are applied end-to-start so each splice leaves the offsets of
/// the not-yet-applied edits valid.
#[must_use]
pub fn apply_pass(source: &str, fixes: &[Fix], tier: Tier) -> Pass {
    let mut candidates: Vec<&Fix> = fixes
        .iter()
        .filter(|fix| tier.admits(fix.safety) && applicable(fix, source))
        .collect();
    candidates.sort_by_key(|fix| fix.edits.iter().map(|edit| edit.span.start).min());

    let mut accepted: Vec<&Edit> = Vec::new();
    let mut taken: Vec<Range<usize>> = Vec::new();
    let (mut applied, mut deferred) = (0, 0);
    for fix in candidates {
        let conflicts = fix
            .edits
            .iter()
            .any(|edit| taken.iter().any(|span| overlaps(&edit.span, span)));
        if conflicts {
            deferred += 1;
            continue;
        }
        for edit in &fix.edits {
            taken.push(edit.span.clone());
            accepted.push(edit);
        }
        applied += 1;
    }

    // Replace before inserting at a shared start so offsets still address source bytes.
    accepted.sort_by_key(|edit| std::cmp::Reverse((edit.span.start, edit.span.end)));
    let mut output = source.to_owned();
    for edit in accepted {
        output.replace_range(edit.span.clone(), &edit.replacement);
    }
    Pass {
        output,
        applied,
        deferred,
    }
}

/// Why the fixed-point loop stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// Evaluation failed before another safe fix pass could be chosen.
    Incomplete,
    /// No applicable fix remained; the text is at a fixed point.
    Converged,
    /// The pass cap was hit before convergence.
    Capped,
    /// A pass reproduced an earlier state; conflicting fixes were oscillating.
    Cycle,
}

/// Outcome of one loop step.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The pass changed the text; `String` is the new source to re-lint.
    Applied(String),
    /// The loop should stop for the given reason; the current source is final.
    Done(Stop),
}

/// Convergence guard for the fixed-point loop: caps passes and detects cycles by
/// remembering every source state already seen: the circular-fix guard.
pub struct Session {
    seen: HashSet<String>,
    passes: usize,
    cap: usize,
}

impl Session {
    /// Advance only after the shared run contract establishes complete evaluation.
    /// # Errors
    /// Rejects partial or planned work before applying any edits.
    pub fn step_report(
        &mut self,
        source: &str,
        report: &super::run_results::RunReport,
        tier: Tier,
    ) -> Result<Step, String> {
        if report.completion() != super::run_results::Completion::Complete || report.planned() {
            let errors: Vec<_> = report
                .artifacts()
                .iter()
                .flat_map(super::run_results::ArtifactReport::failures)
                .map(|failure| format!("{}: {failure}", failure.subject))
                .collect();
            return Err(if errors.is_empty() {
                "cannot fix an incomplete or planned run".into()
            } else {
                errors.join("; ")
            });
        }
        let fixes: Vec<_> = report
            .artifacts()
            .iter()
            .flat_map(super::run_results::ArtifactReport::findings)
            .filter_map(|finding| finding.fix.clone())
            .collect();
        Ok(self.step(source, &fixes, tier))
    }

    /// Default pass cap: ten passes, the ceiling mainstream linters settled on.
    pub const DEFAULT_CAP: usize = 10;

    /// Seed the guard with the starting source so a fix that reverts to it is a
    /// cycle, not progress.
    #[must_use]
    pub fn new(source: &str) -> Self {
        let mut seen = HashSet::new();
        seen.insert(source.to_owned());
        Self {
            seen,
            passes: 0,
            cap: Self::DEFAULT_CAP,
        }
    }

    /// Passes applied so far.
    #[must_use]
    pub fn passes(&self) -> usize {
        self.passes
    }

    /// Apply one pass and decide whether to continue. Returns [`Step::Applied`]
    /// with the next source, or [`Step::Done`] when converged, capped, or cycling.
    pub fn step(&mut self, source: &str, fixes: &[Fix], tier: Tier) -> Step {
        let pass = apply_pass(source, fixes, tier);
        if pass.applied == 0 {
            return Step::Done(Stop::Converged);
        }
        if self.passes >= self.cap {
            return Step::Done(Stop::Capped);
        }
        if !self.seen.insert(pass.output.clone()) {
            return Step::Done(Stop::Cycle);
        }
        self.passes += 1;
        Step::Applied(pass.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe(start: usize, end: usize, replacement: &str) -> Fix {
        Fix {
            safety: FixSafety::Safe,
            edits: vec![Edit {
                span: start..end,
                replacement: replacement.into(),
            }],
        }
    }

    #[test]
    fn applies_a_single_edit() {
        let pass = apply_pass("utilise it", &[safe(0, 7, "use")], Tier::Safe);
        assert_eq!(pass.output, "use it");
        assert_eq!((pass.applied, pass.deferred), (1, 0));
    }

    #[test]
    fn applies_disjoint_edits_without_shifting_offsets() {
        // Both spans index the original text. The first replacement is longer than
        // the bytes it replaces, so applying it before the later edit would shift
        // that edit's offset; end-to-start application keeps every offset valid.
        let fixes = [safe(0, 1, "AAAA"), safe(5, 6, "B")];
        let pass = apply_pass("abcdef", &fixes, Tier::Safe);
        assert_eq!(pass.output, "AAAAbcdeB");
        assert_eq!(pass.applied, 2);
    }

    #[test]
    fn applies_a_zero_width_insertion() {
        // A zero-width span inserts without replacing; two distinct insertions at
        // the same point do not overlap, so both land.
        let fixes = [safe(3, 3, "X"), safe(0, 0, "Y")];
        let pass = apply_pass("abc", &fixes, Tier::Safe);
        assert_eq!(pass.output, "YabcX");
        assert_eq!((pass.applied, pass.deferred), (2, 0));
    }

    #[test]
    fn boundary_insertions_remain_anchored_to_source() {
        for inserted in ["X", "é", "🙂"] {
            for reverse in [false, true] {
                for atomic in [false, true] {
                    let mut fixes = vec![safe(0, 0, inserted), safe(0, 1, "A"), safe(1, 1, "!")];
                    if reverse {
                        fixes.reverse();
                    }
                    if atomic {
                        fixes = vec![Fix {
                            safety: FixSafety::Safe,
                            edits: fixes.into_iter().flat_map(|fix| fix.edits).collect(),
                        }];
                    }
                    let pass = apply_pass("abc", &fixes, Tier::Safe);
                    assert_eq!(pass.output, format!("{inserted}A!bc"));
                    assert_eq!((pass.applied, pass.deferred), (fixes.len(), 0));
                }
            }
        }
    }

    #[test]
    fn coincident_insertions_keep_reverse_acceptance_order() {
        let pass = apply_pass("abc", &[safe(0, 0, "X"), safe(0, 0, "é")], Tier::Safe);
        assert_eq!(pass.output, "éXabc");
        assert_eq!((pass.applied, pass.deferred), (2, 0));
    }

    #[test]
    fn defers_a_conflicting_edit_lowest_offset_wins() {
        let fixes = [safe(2, 6, "X"), safe(0, 4, "Y")];
        let pass = apply_pass("abcdefgh", &fixes, Tier::Safe);
        // The lower-offset fix (0..4) wins; the overlapping 2..6 is deferred.
        assert_eq!(pass.output, "Yefgh");
        assert_eq!((pass.applied, pass.deferred), (1, 1));
    }

    #[test]
    fn tier_gate_excludes_unsafe_and_display() {
        let unsafe_fix = Fix {
            safety: FixSafety::Unsafe,
            edits: vec![Edit {
                span: 0..1,
                replacement: "Z".into(),
            }],
        };
        let display_fix = Fix {
            safety: FixSafety::Display,
            edits: vec![Edit {
                span: 1..2,
                replacement: "Q".into(),
            }],
        };
        let fixes = [unsafe_fix, display_fix];
        assert_eq!(apply_pass("ab", &fixes, Tier::Safe).applied, 0);
        assert_eq!(apply_pass("ab", &fixes, Tier::Unsafe).applied, 1);
    }

    #[test]
    fn one_conflicting_edit_defers_the_entire_atomic_fix() {
        let atomic = Fix {
            safety: FixSafety::Safe,
            edits: vec![
                Edit {
                    span: 1..1,
                    replacement: "é".into(),
                },
                Edit {
                    span: 1..3,
                    replacement: "X".into(),
                },
                Edit {
                    span: 4..5,
                    replacement: "Y".into(),
                },
            ],
        };
        let pass = apply_pass("abcde", &[safe(0, 2, "A"), atomic], Tier::Safe);
        assert_eq!(pass.output, "Acde");
        assert_eq!((pass.applied, pass.deferred), (1, 1));
    }

    #[test]
    fn unicode_boundary_composition_is_independent_of_fix_order() {
        let source = "aéb";
        let boundaries = [0, 1, 3, 4];
        for start in boundaries {
            for end in boundaries.into_iter().filter(|end| *end > start) {
                for point in [start, end] {
                    for replacement in ["", "A", "🙂"] {
                        let expected = if point == start {
                            format!("{}é{replacement}{}", &source[..start], &source[end..])
                        } else {
                            format!("{}{replacement}é{}", &source[..start], &source[end..])
                        };
                        let mut fixes = [safe(point, point, "é"), safe(start, end, replacement)];
                        for _ in 0..2 {
                            let pass = apply_pass(source, &fixes, Tier::Safe);
                            assert_eq!(pass.output, expected);
                            assert_eq!((pass.applied, pass.deferred), (2, 0));
                            fixes.reverse();
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rejects_an_internally_overlapping_fix() {
        let fix = Fix {
            safety: FixSafety::Safe,
            edits: vec![
                Edit {
                    span: 0..3,
                    replacement: "x".into(),
                },
                Edit {
                    span: 2..4,
                    replacement: "y".into(),
                },
            ],
        };
        assert_eq!(apply_pass("abcde", &[fix], Tier::Safe).applied, 0);
    }

    #[test]
    fn rejects_an_edit_off_a_char_boundary() {
        // "é" is two bytes; a span ending mid-character is not applicable.
        let fix = safe(0, 1, "e");
        assert_eq!(apply_pass("é", &[fix], Tier::Safe).applied, 0);
    }

    #[test]
    fn session_converges_when_no_fix_applies() {
        let mut session = Session::new("clean");
        assert_eq!(
            session.step("clean", &[], Tier::Safe),
            Step::Done(Stop::Converged)
        );
    }

    #[test]
    fn session_detects_an_oscillating_cycle() {
        // A fix that turns the source back into a previously seen state stops as a
        // cycle rather than looping forever.
        let mut session = Session::new("a");
        let to_b = safe(0, 1, "b");
        let Step::Applied(next) = session.step("a", &[to_b], Tier::Safe) else {
            panic!("first pass should apply");
        };
        assert_eq!(next, "b");
        let to_a = safe(0, 1, "a");
        assert_eq!(
            session.step("b", &[to_a], Tier::Safe),
            Step::Done(Stop::Cycle)
        );
    }

    #[test]
    fn session_caps_runaway_passes() {
        let mut session = Session::new("0");
        let mut source = String::from("0");
        let mut counter = 0u8;
        loop {
            // Each pass rewrites to a brand-new state, so only the cap can stop it.
            counter += 1;
            let next = char::from(b'a' + counter);
            let fix = safe(0, 1, &next.to_string());
            match session.step(&source, &[fix], Tier::Safe) {
                Step::Applied(output) => source = output,
                Step::Done(stop) => {
                    assert_eq!(stop, Stop::Capped);
                    break;
                }
            }
        }
        assert_eq!(session.passes(), Session::DEFAULT_CAP);
    }
}
