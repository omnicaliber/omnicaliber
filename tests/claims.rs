//! The pure claim overlay: identity, the fail-closed egress gate, extraction
//! states, and the four-verdict quadrant (ADR 0023).
#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]
use omnicaliber_core::claims::{
    Claim, ClaimOverlay, ConceptKind, ExtractionState, Feature, Verdict,
};

#[test]
fn a_claim_defaults_to_verifiable_with_unresolved_features() {
    let claim = Claim::new(0, 0..10, "Rust shipped");
    assert_eq!(claim.kind, ConceptKind::CLAIM);
    assert_eq!(claim.kind.as_str(), "claim/Claim@1");
    assert!(claim.verifiable);
    assert_eq!(claim.span, 0..10);
    assert_eq!(claim.supporting_spans, [] as [std::ops::Range<usize>; 0]);
    // No gate has run, so the claim is not cleared and carries no salience.
    assert!(!claim.open_world_cleared());
    assert_eq!(claim.salience_value(), 0.0);
}

#[test]
fn the_gate_fails_closed_without_a_suitability_judgment() {
    let mut claim = Claim::new(0, 0..10, "internal metric");
    assert!(
        !claim.open_world_cleared(),
        "missing suitability must not clear"
    );
    claim.open_world_suitable = Some(Feature::new(false, "omnicaliber/fact-check", "jev", 0.1));
    assert!(
        !claim.open_world_cleared(),
        "an unsuitable claim is withheld"
    );
    claim.open_world_suitable = Some(Feature::new(true, "omnicaliber/fact-check", "jev", 0.1));
    assert!(claim.open_world_cleared(), "suitable and verifiable clears");
    claim.verifiable = false;
    assert!(!claim.open_world_cleared(), "a non-claim never clears");
}

#[test]
fn an_incomplete_extraction_is_not_a_clean_document() {
    let present = ClaimOverlay::builder(ExtractionState::Present).build();
    assert!(present.is_complete());
    for state in [
        ExtractionState::Absent,
        ExtractionState::Unknown,
        ExtractionState::Failed,
    ] {
        assert!(!ClaimOverlay::builder(state).build().is_complete());
    }
}

#[test]
fn the_overlay_preserves_claims_in_build_order() {
    let mut overlay = ClaimOverlay::builder(ExtractionState::Present);
    overlay.claim(Claim::new(0, 0..5, "first"));
    overlay.claim(Claim::new(1, 6..11, "second"));
    let overlay = overlay.build();
    let texts: Vec<_> = overlay.claims().map(|claim| claim.text.as_str()).collect();
    assert_eq!(texts, ["first", "second"]);
}

#[test]
fn the_four_verdicts_cover_the_support_contradict_quadrant() {
    assert_eq!(Verdict::from_scores(0.9, 0.1, 0.5), Verdict::Supported);
    assert_eq!(Verdict::from_scores(0.1, 0.9, 0.5), Verdict::Contradicted);
    assert_eq!(
        Verdict::from_scores(0.1, 0.1, 0.5),
        Verdict::InsufficientEvidence
    );
    assert_eq!(Verdict::from_scores(0.9, 0.9, 0.5), Verdict::Ambiguous);
    // The threshold is inclusive, matching the decision-threshold convention.
    assert_eq!(Verdict::from_scores(0.5, 0.49, 0.5), Verdict::Supported);
    assert_eq!(
        Verdict::InsufficientEvidence.finding_code(),
        "insufficient-evidence"
    );
}

#[test]
fn overlay_retains_primary_and_supporting_claim_fragments() {
    let mut claim = Claim::new(0, 0..4, "The Eiffel Tower is in Paris.");
    claim.supporting_spans = vec![6..18, 20..33];
    let mut builder = ClaimOverlay::builder(ExtractionState::Present);
    builder.claim(claim.clone());
    let overlay = builder.build();
    assert_eq!(overlay.claims().next(), Some(&claim));
}
