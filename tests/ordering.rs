//! Public-API tests for the ordering-rule family, one worked killer example per
//! artifact type from the temporal/ordering research
//! (§7). Each test builds the trace an extractor would emit for that format and
//! runs the named Dwyer pattern the research recommends, showing the *same* small
//! vocabulary ([`Check`]) covers every format.
//!
//! The metric cases from §7 (a disclosure "within N seconds" of its claim, MTL)
//! are exercised by the timed examples below: the clock-free
//! [`transcript_disclaimer_precedes_claim`] checks only ordering, while
//! [`transcript_disclaimer_within_seconds_of_claim`] adds the metric bound built
//! from real cue timecodes, and [`media_photosensitivity_flash_window`] is the
//! WCAG 2.3.1 sliding-window case.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use omnicaliber_core::artifacts::audio::{Cue, Document, Transcription};
use omnicaliber_core::audio::timed_observations;
use omnicaliber_core::ordering::{Check, Metric, Observation, Proposition, Scope, Subject, Trace};
use omnicaliber_core::references::ArtifactRef;
use omnicaliber_core::relationships::{Direction, EdgeKind, NodeRef, RelationshipGraph};

fn prop(id: &'static str) -> Proposition {
    Proposition::new(id)
}

fn subject(key: &str) -> Subject {
    Subject::new(key)
}

/// A validated transcript from `(text, start, end)` cue triples, for the timed
/// examples. Cue texts are joined by single spaces, so a cue's byte span is
/// predictable from its position.
fn transcript(cues: &[(&str, f64, f64)], duration: f64) -> Document {
    let cues = cues
        .iter()
        .map(|&(text, start, end)| Cue {
            confidence: None,
            text: text.to_owned(),
            start,
            end,
            speaker: None,
        })
        .collect();
    Document::from_transcription(Transcription {
        complete: None,
        omissions: Vec::new(),
        duration,
        provider: "test-asr".to_owned(),
        language: None,
        cues,
    })
    .unwrap()
}

// --- Prose / Markdown docs: define-before-use (Precedence), the headline case ---

/// An acronym must be expanded before its first bare use. Vale's `conditional`
/// check ships exactly this for prose; here it is one `Check::precedence` over
/// the token stream an acronym extractor would emit.
#[test]
fn prose_acronym_expanded_before_first_bare_use() {
    let expand = prop("acronym.expansion");
    let bare = prop("acronym.bare-use");
    let rule = Check::precedence(expand.clone(), bare.clone());

    // "...the FFT runs in O(n log n). The Fast Fourier Transform (FFT) is..."
    // The bare use at the top precedes the expansion below it.
    let bad = Trace::ordered(vec![
        Observation::subject(bare.clone(), subject("FFT"), 8..11),
        Observation::subject(expand.clone(), subject("FFT"), 40..65),
    ])
    .complete(true);
    let report = rule.evaluate(&bad);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].span, Some(8..11));
    assert_eq!(report.violations[0].subject, Some(subject("FFT")));

    // Reorder so the expansion comes first: clean.
    let good = Trace::ordered(vec![
        Observation::subject(expand, subject("FFT"), 8..33),
        Observation::subject(bare, subject("FFT"), 50..53),
    ])
    .complete(true);
    assert!(rule.evaluate(&good).is_clean());
}

/// The dual occurrence constraint: an acronym is expanded *at most once*; a
/// re-expansion later in the same document is noise. Counted per subject, so one
/// acronym's re-expansion does not implicate another's single expansion.
#[test]
fn prose_acronym_expanded_at_most_once() {
    let expand = prop("acronym.expansion");
    let trace = Trace::ordered(vec![
        Observation::subject(expand.clone(), subject("FFT"), 0..25),
        Observation::subject(expand.clone(), subject("DFT"), 40..70),
        Observation::subject(expand, subject("FFT"), 120..145),
    ]);
    let report = Check::bounded_existence(prop("acronym.expansion"), 1).evaluate(&trace);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].subject, Some(subject("FFT")));
    assert_eq!(report.violations[0].span, Some(120..145));
}

// --- Legal / contract text: Defined Term before use, scoped to the body ---

/// A capitalized Defined Term must be defined before it is used. The definitions
/// live in a Definitions section; the rule is enforced only *after* that section
/// begins (`Scope::After`), so a bare mention of the phrase in the recitals/title
/// before definitions start is not a violation.
#[test]
fn legal_defined_term_used_before_definition() {
    let define = prop("legal.definition");
    let use_ = prop("legal.use");
    let definitions_section = prop("legal.definitions-heading");
    let rule = Check::precedence(define.clone(), use_.clone())
        .within(Scope::After(definitions_section.clone()));

    // Title mentions the phrase (out of scope), then the Definitions section
    // defines "Confidential Information" but NOT "Affiliate", and the body uses
    // both. Only the undefined "Affiliate" use is flagged.
    let trace = Trace::ordered(vec![
        Observation::subject(use_.clone(), subject("Confidential Information"), 0..24), // title
        Observation::anonymous(definitions_section, 30..42),                            // boundary
        Observation::subject(define, subject("Confidential Information"), 50..90),
        Observation::subject(use_.clone(), subject("Affiliate"), 120..129),
        Observation::subject(use_, subject("Confidential Information"), 140..164),
    ])
    .complete(true);

    let report = rule.evaluate(&trace);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].subject, Some(subject("Affiliate")));
    assert_eq!(report.violations[0].span, Some(120..129));
}

// --- Audio transcript: disclosure-before-claim (Precedence), no clock needed ---

/// A "not financial advice" disclaimer must precede the investment claim it
/// gates, and a recording-consent statement must precede substantive content.
/// This is the ordering half of the §7 timed-media compliance case; the metric
/// half ("within N seconds") is deferred with MTL.
#[test]
fn transcript_disclaimer_precedes_claim() {
    let disclaimer = prop("transcript.disclaimer");
    let claim = prop("transcript.forward-looking-claim");
    let rule = Check::precedence(disclaimer.clone(), claim.clone());

    // The claim is made, and only afterwards is the safe-harbor caution read:
    // a precedence violation. Subject-less, because there is one disclaimer that
    // must gate the claim stream.
    let bad = Trace::ordered(vec![
        Observation::anonymous(claim.clone(), 300..360),
        Observation::anonymous(disclaimer.clone(), 800..900),
    ])
    .complete(true);
    let report = rule.evaluate(&bad);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].span, Some(300..360));
    assert_eq!(report.violations[0].subject, None);

    // Caution first, then the claim: clean.
    let good = Trace::ordered(vec![
        Observation::anonymous(disclaimer, 10..110),
        Observation::anonymous(claim, 300..360),
    ])
    .complete(true);
    assert!(rule.evaluate(&good).is_clean());
}

/// On a transcript the engine only captured a slice of, a claim with no visible
/// preceding disclaimer is *inconclusive*, not a false positive: the caution may
/// have been read in an unanalyzed earlier segment.
#[test]
fn transcript_incomplete_slice_is_inconclusive() {
    let disclaimer = prop("transcript.disclaimer");
    let claim = prop("transcript.forward-looking-claim");
    let trace = Trace::ordered(vec![Observation::anonymous(claim.clone(), 0..60)]).complete(false);
    let report = Check::precedence(disclaimer, claim).evaluate(&trace);
    assert_eq!(report.violations, []);
    assert_eq!(report.inconclusive.len(), 1);
    assert_eq!(report.inconclusive[0].subject, None);
    assert_eq!(report.inconclusive[0].span, Some(0..60));
}

/// The metric half of the §7 compliance case, built from real cue timecodes. A
/// "not financial advice" disclaimer must fall **within 30 seconds** of the claim
/// it gates, not merely somewhere earlier. [`timed_observations`] wires the
/// transcript's `Cue { start, end }` timings into the ordering trace as
/// millisecond coordinates; the rule then measures the gap.
#[test]
fn transcript_disclaimer_within_seconds_of_claim() {
    let disclaimer = prop("transcript.disclaimer");
    let claim = prop("transcript.forward-looking-claim");
    let rule = Check::precedence(disclaimer.clone(), claim.clone())
        .within_metric(Metric::Milliseconds(30_000));

    // Transcript text is "disclaimer claim": the disclaimer cue spans bytes 0..10,
    // the claim cue 11..16 (joined by one space). The extractor hands those spans,
    // already classified, to the trace builder, which reads each cue's start time.
    let spans = vec![
        (disclaimer.clone(), None, 0..10),
        (claim.clone(), None, 11..16),
    ];

    // Disclaimer at 5s, claim at 40s: 35s apart, beyond the 30s bound.
    let far = transcript(&[("disclaimer", 5.0, 8.0), ("claim", 40.0, 44.0)], 60.0);
    let report =
        rule.evaluate(&Trace::ordered(timed_observations(&far, spans.clone())).complete(true));
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].span, Some(11..16));

    // Disclaimer at 5s, claim at 20s: 15s apart, within bound.
    let near = transcript(&[("disclaimer", 5.0, 8.0), ("claim", 20.0, 24.0)], 60.0);
    assert!(
        rule.evaluate(&Trace::ordered(timed_observations(&near, spans)).complete(true))
            .is_clean()
    );
}

/// WCAG 2.3.1 photosensitivity over a media timeline: nothing may flash more than
/// three times in any one-second window. A sliding-window count, built by hand
/// here as the per-frame flash stream a video extractor would emit.
#[test]
fn media_photosensitivity_flash_window() {
    let flash = prop("video.flash");
    let rule = Check::within_window(flash.clone(), Metric::Milliseconds(1_000), 3);

    // Four flashes within 900ms: a seizure risk, flagged on the fourth.
    let flashes_at = |times: &[u64]| {
        Trace::ordered(
            times
                .iter()
                .enumerate()
                .map(|(index, &millis)| {
                    Observation::anonymous(flash.clone(), index..index + 1)
                        .at(Metric::Milliseconds(millis))
                })
                .collect(),
        )
    };
    let report = rule.evaluate(&flashes_at(&[0, 250, 500, 750]));
    assert_eq!(report.violations.len(), 1);

    // Three flashes per second sustained: at the threshold, not over it.
    assert!(
        rule.evaluate(&flashes_at(&[0, 500, 1_000, 1_500, 2_000]))
            .is_clean()
    );
}

// --- Published doc: no DRAFT/TODO survives publication (Absence, scoped) ---

/// A `TODO`/`DRAFT` marker must not survive after the document is marked
/// published. Markers in the working notes before the publish boundary are fine;
/// any after it are violations.
#[test]
fn published_doc_has_no_surviving_todo() {
    let todo = prop("marker.todo");
    let published = prop("doc.published-boundary");
    let rule = Check::absence(todo.clone()).within(Scope::After(published.clone()));

    let trace = Trace::ordered(vec![
        Observation::anonymous(todo.clone(), 0..6), // in the drafting notes, fine
        Observation::anonymous(published, 50..60),  // boundary
        Observation::anonymous(todo.clone(), 200..206),
        Observation::anonymous(todo, 450..456),
    ]);
    let report = rule.evaluate(&trace);
    assert_eq!(report.violations.len(), 2);
    assert_eq!(report.violations[0].span, Some(200..206));
    assert_eq!(report.violations[1].span, Some(450..456));
}

// --- Spec / requirements over the relationship overlay: Response via reachability ---

fn requirement_node(id: &str) -> NodeRef {
    NodeRef::artifact(ArtifactRef {
        project: "docs".into(),
        path: format!("requirements/{id}.md"),
        revision: "r1".into(),
    })
}

fn test_node(id: &str) -> NodeRef {
    NodeRef::artifact(ArtifactRef {
        project: "tests".into(),
        path: format!("tests/{id}.rs"),
        revision: "r1".into(),
    })
}

/// Response over a non-linear structure. "Every requirement is eventually
/// covered by a test" is the Response pattern, but when the relation is a graph
/// edge rather than reading order it does **not** go through the linear engine:
/// over the [relationship overlay](omnicaliber_core::relationships) it is a
/// one-hop reachability query (`neighbors` over `core.covers`), exactly the reuse
/// the research calls for ("eventually followed by" becomes "an incoming
/// covers-edge exists"). This test exercises that overlay path; the linear
/// `Pattern::Response` engine is exercised by [`claim_eventually_cited`] below.
#[test]
fn requirement_covered_by_a_test_over_the_overlay() {
    let covers = EdgeKind::new("core.covers");
    let mut builder = RelationshipGraph::builder().complete(true);
    // R1 and R3 are covered; R2 is not.
    builder.add_edge(
        test_node("auth"),
        requirement_node("R1"),
        covers.clone(),
        Some(0..40),
    );
    builder.add_node(requirement_node("R2"));
    builder.add_edge(
        test_node("export"),
        requirement_node("R3"),
        covers.clone(),
        Some(0..30),
    );
    let overlay = builder.build();

    let requirements = [
        requirement_node("R1"),
        requirement_node("R2"),
        requirement_node("R3"),
    ];
    let uncovered: Vec<&NodeRef> = requirements
        .iter()
        .filter(|requirement| {
            overlay
                .neighbors(requirement, &covers, Direction::Incoming)
                .unwrap()
                .is_empty()
        })
        .collect();

    // Only an overlay that has every test in scope can make this absence claim.
    assert!(overlay.is_complete());
    assert_eq!(uncovered, vec![&requirement_node("R2")]);
}

/// Response over reading order, through the linear engine: every factual claim
/// must eventually be paired with a supporting citation (research §7). Each claim
/// is matched to *its own* citation by subject, so one uncited claim does not
/// implicate a cited one.
#[test]
fn claim_eventually_cited() {
    let claim = prop("prose.claim");
    let citation = prop("prose.citation");
    let rule = Check::response(claim.clone(), citation.clone());

    // C1 is cited later; C2 never is.
    let trace = Trace::ordered(vec![
        Observation::subject(claim.clone(), subject("C1"), 0..30),
        Observation::subject(claim, subject("C2"), 40..70),
        Observation::subject(citation, subject("C1"), 80..95),
    ])
    .complete(true);
    let report = rule.evaluate(&trace);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].subject, Some(subject("C2")));
    assert_eq!(report.violations[0].span, Some(40..70));
}

#[test]
fn a_disclosure_with_no_time_cannot_borrow_an_earlier_timestamp() {
    let disclosure = prop("disclose");
    let claim = prop("claim");
    let rule = Check::precedence(disclosure.clone(), claim.clone())
        .within_metric(Metric::Milliseconds(500));
    let trace = Trace::ordered(vec![
        Observation::anonymous(disclosure.clone(), 0..1).at(Metric::Milliseconds(10)),
        Observation::anonymous(disclosure, 1..2),
        Observation::anonymous(claim, 2..3).at(Metric::Milliseconds(20)),
    ])
    .complete(true);
    let report = rule.evaluate(&trace);
    assert!(!report.is_clean());
    assert_eq!(report.inconclusive[0].span, Some(2..3));
    assert_eq!(report.violations, []);
}

#[test]
fn a_caption_in_time_counts_even_with_unmeasured_or_late_answers() {
    let speech = prop("speech");
    let caption = prop("caption");
    let check =
        Check::response(speech.clone(), caption.clone()).within_metric(Metric::Milliseconds(100));
    let trace = Trace::ordered(vec![
        Observation::anonymous(speech, 0..1).at(Metric::Milliseconds(100)),
        Observation::anonymous(caption.clone(), 1..2),
        Observation::anonymous(caption.clone(), 2..3).at(Metric::Milliseconds(300)),
        Observation::anonymous(caption, 3..4).at(Metric::Milliseconds(200)),
    ])
    .complete(true);
    assert!(check.evaluate(&trace).is_clean());
}

#[test]
fn a_flash_window_preserves_both_breaches_and_unknown_coordinates() {
    let flash = prop("flash");
    let check = Check::within_window(flash.clone(), Metric::Milliseconds(1000), 1);
    let trace = Trace::ordered(vec![
        Observation::anonymous(flash.clone(), 0..1).at(Metric::Milliseconds(100)),
        Observation::anonymous(flash.clone(), 1..2).at(Metric::Frames(1)),
        Observation::anonymous(flash.clone(), 2..3).at(Metric::Milliseconds(50)),
        Observation::anonymous(flash, 3..4).at(Metric::Milliseconds(1100)),
    ]);
    let report = check.evaluate(&trace);
    assert_eq!(report.inconclusive.len(), 2);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].span, Some(3..4));
}

#[test]
fn matching_roles_require_distinct_occurrences() {
    let step = prop("step");
    let trace = Trace::ordered(vec![
        Observation::anonymous(step.clone(), 0..1),
        Observation::anonymous(step.clone(), 1..2),
    ])
    .complete(true);
    let before = Check::precedence(step.clone(), step.clone()).evaluate(&trace);
    let after = Check::response(step.clone(), step).evaluate(&trace);
    assert_eq!(before.violations.len(), 1);
    assert_eq!(before.violations[0].span, Some(0..1));
    assert_eq!(after.violations.len(), 1);
    assert_eq!(after.violations[0].span, Some(1..2));
}

#[test]
fn a_single_event_cannot_prove_a_later_cause_on_an_incomplete_trace() {
    let step = prop("step");
    let rule = Check::precedence(step.clone(), step.clone());
    let trace = Trace::ordered(vec![Observation::anonymous(step, 0..1)]);
    let report = rule.evaluate(&trace);
    assert_eq!(report.violations, []);
    assert_eq!(report.inconclusive.len(), 1);
    assert_eq!(report.inconclusive[0].span, Some(0..1));
}
