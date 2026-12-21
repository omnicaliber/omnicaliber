//! Acceptance transfer must abstain when occurrence history is unknowable.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    artifacts::{
        evidence::Snapshot,
        mapped_text::{MappedText, NodeLocation},
    },
    finding_management::{
        baseline::Baseline,
        revisions::{Anchor, DocumentId, Evaluation, Occurrence, Revision, State},
    },
};
use std::collections::BTreeSet;

fn revision(snapshot: &str, texts: &[&str]) -> Revision {
    let evaluation = Evaluation {
        check: "test/check".into(),
        semantics: "v1".into(),
        extraction: "provider-v1:settings-a".into(),
        scope: "body sentences".into(),
        complete: true,
        absence_complete: true,
    };
    Revision {
        document: DocumentId {
            namespace: "test".into(),
            id: "document".into(),
        },
        snapshot: snapshot.into(),
        representation: snapshot.into(),
        evaluations: vec![evaluation.clone()],
        failures: Vec::new(),
        occurrences: texts
            .iter()
            .enumerate()
            .map(|(i, text)| Occurrence {
                id: format!("{snapshot}:{i}"),
                evaluation: evaluation.clone(),
                positions: std::iter::once(i * 100..i * 100 + text.len()).collect(),
                anchors: vec![Anchor {
                    role: "primary".into(),
                    story: "body".into(),
                    text: (*text).into(),
                    occurrences: texts.iter().filter(|t| *t == text).count(),
                }],
                message: "finding".into(),
                locations: Vec::new(),
            })
            .collect(),
    }
}
fn baseline(old: Revision) -> Baseline {
    let accepted = BTreeSet::from([old.occurrences[0].id.clone()]);
    let mut result = Baseline::empty();
    result
        .insert_revision("before.docx", old, accepted)
        .unwrap();
    result
}
#[test]
fn unique_evidence_survives_insert_delete_move_and_display_edits() {
    let old = revision("old", &["Problem sentence."]);
    let baseline = baseline(old);
    for mut new in [
        revision("insert", &["Other.", "Problem sentence."]),
        revision("move", &["Problem sentence.", "Other."]),
        revision("format", &["Problem sentence."]),
    ] {
        for occurrence in &mut new.occurrences {
            occurrence.message = "new wording".into();
        }
        let result = baseline.apply_revision(&new).unwrap();
        let found = result.matches.iter().find(|m| m.accepted).unwrap();
        assert_eq!(found.state, State::Exact);
        assert_eq!(found.candidates, vec!["old:0"]);
    }
}
#[test]
fn identical_snapshot_can_locate_duplicates_but_changed_snapshot_cannot() {
    let old = revision("old", &["X", "X"]);
    let baseline = baseline(old.clone());
    let unchanged = baseline.apply_revision(&old).unwrap();
    assert!(unchanged.matches[0].accepted);
    assert!(!unchanged.matches[1].accepted);
    for new in [
        revision("insert", &["X", "X", "X"]),
        revision("delete", &["X"]),
        revision("reorder", &["X", "X"]),
    ] {
        let result = baseline.apply_revision(&new).unwrap();
        assert!(
            result
                .matches
                .iter()
                .all(|m| m.state == State::Ambiguous && !m.accepted)
        );
        assert!(result.previous.iter().all(|p| !p.resolved));
    }
}
#[test]
fn unreported_duplicates_are_part_of_the_input_census() {
    let mut old = revision("old", &["X"]);
    old.occurrences[0].anchors[0].occurrences = 2;
    let result = baseline(old)
        .apply_revision(&revision("new", &["X"]))
        .unwrap();
    assert_eq!(result.matches[0].state, State::Ambiguous);
    assert!(!result.matches[0].accepted);
}
#[test]
fn changed_support_copies_and_incompatible_runs_never_transfer() {
    let mut old = revision("old", &["Problem"]);
    old.occurrences[0].anchors.push(Anchor {
        role: "support".into(),
        story: "body".into(),
        text: "Evidence".into(),
        occurrences: 1,
    });
    let baseline = baseline(old.clone());
    let mut new = old.clone();
    new.snapshot = "new".into();
    new.representation = "new".into();
    new.occurrences[0].anchors[1].text = "Edited evidence".into();
    assert!(!baseline.apply_revision(&new).unwrap().matches[0].accepted);
    new = old.clone();
    new.document.id = "copy".into();
    assert!(!baseline.apply_revision(&new).unwrap().matches[0].accepted);
    for change in ["semantics", "extraction", "scope", "complete"] {
        new = old.clone();
        match change {
            "semantics" => new.occurrences[0].evaluation.semantics = "v2".into(),
            "extraction" => new.occurrences[0].evaluation.extraction = "provider-v2".into(),
            "scope" => new.occurrences[0].evaluation.scope = "footer".into(),
            _ => new.occurrences[0].evaluation.complete = false,
        }
        new.evaluations = vec![new.occurrences[0].evaluation.clone()];
        let result = baseline.apply_revision(&new).unwrap();
        assert_eq!(result.matches[0].state, State::Unassessed);
        assert!(!result.matches[0].accepted);
        assert!(!result.previous[0].resolved);
    }
}
#[test]
fn only_complete_compatible_absence_resolves_a_previous_finding() {
    let old = revision("old", &["Problem"]);
    let baseline = baseline(old);
    let mut clean = revision("new", &[]);
    assert!(baseline.apply_revision(&clean).unwrap().previous[0].resolved);
    clean.failures.push("missing footer".into());
    assert!(!baseline.apply_revision(&clean).unwrap().previous[0].resolved);
    clean.failures.clear();
    clean.evaluations.clear();
    assert!(!baseline.apply_revision(&clean).unwrap().previous[0].resolved);
}
#[test]
fn strict_baseline_roundtrip_and_invalid_occurrences() {
    let baseline = baseline(revision("old", &["X"]));
    let serialized = String::from_utf8(baseline.to_json().unwrap()).unwrap();
    let restored = Baseline::from_json(&serialized).unwrap();
    assert!(
        restored
            .apply_revision(&revision("new", &["X"]))
            .unwrap()
            .matches[0]
            .accepted
    );
    assert!(Baseline::from_json("{\"version\":3,\"entries\":{}}").is_err());
    let mut invalid = revision("new", &["X", "Y"]);
    invalid.occurrences[1].id = invalid.occurrences[0].id.clone();
    assert!(baseline.apply_revision(&invalid).is_err());
}
#[test]
fn mapping_keeps_repeated_unicode_nodes_and_synthetic_separators_distinct() {
    let mut mapped = MappedText::new(Snapshot::new(b"package"), "test-v1".into());
    for i in 0..2 {
        mapped.push(
            "Café 😀",
            NodeLocation {
                pointer: format!("/nodes/{i}"),
                node_id: i.to_string(),
                story: "body".into(),
                ordinal: i + 1,
                headings: vec![],
                cell: None,
                cell_extent: None,
                approximate_page: None,
            },
        );
    }
    let fragments = mapped.fragments("primary", 0..mapped.text().len()).unwrap();
    assert_eq!(fragments.len(), 2);
    assert_ne!(fragments[0].location.pointer, fragments[1].location.pointer);
    assert_eq!(fragments[1].excerpt, "Café 😀");
    assert!(mapped.fragments("primary", 10..12).is_err());
    assert!(mapped.fragments("primary", 4..5).is_err());
}

#[test]
fn different_messages_do_not_distinguish_competing_findings_at_one_address() {
    let mut old = revision("same", &["X", "X"]);
    old.occurrences[1].positions = old.occurrences[0].positions.clone();
    old.occurrences[1].message = "Different wording".into();
    let result = baseline(old.clone()).apply_revision(&old).unwrap();
    assert_eq!(result.matches.len(), 2);
    assert!(
        result
            .matches
            .iter()
            .all(|m| m.state == State::Ambiguous && !m.accepted)
    );
}
