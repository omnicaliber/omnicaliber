//! Stored baseline review preserves acceptance changes and uncertainty.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::finding_management::{
    baseline::{Baseline, diff::Observation},
    revisions::{Anchor, DocumentId, Evaluation, Occurrence, Revision, State},
};

fn revision(snapshot: &str, texts: &[&str]) -> Revision {
    let evaluation = Evaluation {
        check: "test/rule".into(),
        semantics: "v1".into(),
        extraction: "v1".into(),
        scope: "body".into(),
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
fn baseline(path: &str, revision: Revision, indices: &[usize]) -> Baseline {
    let accepted = indices
        .iter()
        .map(|&i| revision.occurrences[i].id.clone())
        .collect();
    let mut baseline = Baseline::empty();
    baseline.insert_revision(path, revision, accepted).unwrap();
    baseline
}

#[test]
fn additions_removals_and_unchanged_count_only_accepted_occurrences() {
    let old = baseline(
        "a",
        revision("old", &["keep", "remove", "unaccepted"]),
        &[0, 1],
    );
    let new = baseline(
        "a",
        revision("new", &["keep", "add", "unaccepted"]),
        &[0, 1],
    );
    let diff = old.diff(&new).unwrap();
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (1, 1, 1)
    );
    assert!(!diff.uncertain);
    assert_eq!(diff.groups[0].added[0].occurrence.anchors[0].text, "add");
    assert_eq!(
        diff.groups[0].removed[0].occurrence.anchors[0].text,
        "remove"
    );
    let changed = baseline(
        "a",
        revision("old", &["keep", "remove", "unaccepted"]),
        &[0, 2],
    );
    let diff = old.diff(&changed).unwrap();
    assert_eq!(diff.rules[0].observations[&Observation::AcceptanceEdit], 2);
    assert_eq!(diff.rules[0].observations.len(), 1);
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (1, 1, 1)
    );
}

#[test]
fn unique_evidence_survives_location_shifts_and_explicit_rename() {
    let old = baseline("old.md", revision("old", &["keep"]), &[0]);
    let new = baseline("new.md", revision("new", &["insertion", "keep"]), &[1]);
    let diff = old.diff(&new).unwrap();
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (0, 0, 1)
    );
    assert_eq!(diff.groups[0].file, "new.md");
    let mut moved = revision("new", &["keep"]);
    moved.document.id = "different-path".into();
    let diff = old.diff(&baseline("new.md", moved, &[0])).unwrap();
    assert_eq!((diff.counts.added, diff.counts.removed), (1, 1));
}

#[test]
fn duplicates_remain_visible_even_when_one_copy_disappears() {
    let old = baseline("a", revision("old", &["copy", "copy"]), &[0]);
    let new = baseline("a", revision("new", &["copy"]), &[0]);
    let diff = old.diff(&new).unwrap();
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (1, 1, 0)
    );
    assert!(diff.uncertain);
    assert_eq!(
        diff.groups[0].added[0].correspondence.state,
        State::Ambiguous
    );
    assert_eq!(diff.groups[0].added[0].correspondence.candidates.len(), 2);
    assert_eq!(old.diff(&old).unwrap().counts.unchanged, 1);
}

#[test]
fn configuration_and_unknown_counts_are_explicit() {
    let old = baseline("a", revision("old", &["keep"]), &[0]);
    for field in ["semantics", "extraction", "scope", "check"] {
        let mut new = revision("new", &["keep"]);
        let e = &mut new.evaluations[0];
        match field {
            "semantics" => e.semantics = "v2".into(),
            "extraction" => e.extraction = "v2".into(),
            "scope" => e.scope = "other".into(),
            _ => e.check = "other/rule".into(),
        }
        new.occurrences[0].evaluation = e.clone();
        let diff = old.diff(&baseline("a", new, &[0])).unwrap();
        assert_eq!(
            (
                diff.counts.added,
                diff.counts.removed,
                diff.counts.unchanged
            ),
            (1, 1, 0)
        );
        assert_eq!(diff.scope_changes.len(), 1);
        let fact = match field {
            "semantics" => Observation::IdentityChanged,
            "extraction" => Observation::ExtractionChanged,
            "scope" => Observation::ScopeChanged,
            _ => Observation::CheckMissing,
        };
        assert!(diff.rules[0].observations.contains_key(&fact));
    }
    let mut new = revision("new", &["keep"]);
    new.occurrences[0].anchors[0].occurrences = 0;
    let diff = old.diff(&baseline("a", new, &[0])).unwrap();
    assert!(diff.uncertain);
    assert_eq!(
        diff.groups[0].added[0].correspondence.state,
        State::Unassessed
    );
}

#[test]
fn empty_and_disjoint_documents_are_counted() {
    let old = baseline("a", revision("old", &["keep"]), &[0]);
    assert_eq!(old.diff(&Baseline::empty()).unwrap().counts.removed, 1);
    assert_eq!(Baseline::empty().diff(&old).unwrap().counts.added, 1);
    assert_eq!(
        Baseline::empty()
            .diff(&Baseline::empty())
            .unwrap()
            .counts
            .unchanged,
        0
    );
}

#[test]
fn asymmetric_scope_guards_do_not_drop_removed_acceptances() {
    let mut old = revision("old", &["keep"]);
    let mut incompatible = old.evaluations[0].clone();
    incompatible.semantics = "another evaluation".into();
    old.evaluations.push(incompatible);
    let old = baseline("a", old, &[0]);
    let new = baseline("a", revision("new", &["keep"]), &[0]);
    let diff = old.diff(&new).unwrap();
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (1, 1, 0)
    );
    assert!(diff.uncertain);
}

#[test]
fn scope_changes_without_acceptances_are_not_hidden() {
    let old = baseline("a", revision("old", &["unaccepted"]), &[]);
    let mut new = revision("new", &["unaccepted"]);
    new.evaluations[0].semantics = "changed".into();
    new.occurrences[0].evaluation = new.evaluations[0].clone();
    let diff = old.diff(&baseline("a", new, &[])).unwrap();
    assert_eq!(diff.scope_changes.len(), 1);
    assert!(diff.groups.is_empty());
}

#[test]
fn a_document_without_occurrences_leaves_no_entry() {
    let clean = baseline("a", revision("new", &[]), &[]);
    assert_eq!(
        clean.to_json().unwrap(),
        Baseline::empty().to_json().unwrap()
    );

    let mut replaced = baseline("a", revision("old", &["fixed"]), &[0]);
    let old = replaced.clone();
    replaced
        .insert_revision("a", revision("new", &[]), [].into())
        .unwrap();
    assert_eq!(
        replaced.to_json().unwrap(),
        Baseline::empty().to_json().unwrap()
    );
    assert_eq!(old.diff(&replaced).unwrap().counts.removed, 1);
}

#[test]
fn competing_occurrences_at_identical_addresses_are_ambiguous() {
    let mut revision = revision("same", &["copy", "copy"]);
    revision.occurrences[1].positions = revision.occurrences[0].positions.clone();
    let old = baseline("a", revision, &[0, 1]);
    let diff = old.diff(&old).unwrap();
    assert_eq!(
        (
            diff.counts.added,
            diff.counts.removed,
            diff.counts.unchanged
        ),
        (2, 2, 0)
    );
    assert!(diff.uncertain);
}

#[test]
fn direct_deserialization_cannot_bypass_validation_against_an_empty_baseline() {
    let valid = baseline("a", revision("old", &["keep"]), &[0]);
    let original = serde_json::to_value(&valid).unwrap();
    for case in [
        "baseline_version",
        "acceptance_version",
        "unknown_id",
        "failure",
        "duplicate_document",
        "incomplete",
    ] {
        let mut value = original.clone();
        match case {
            "baseline_version" => value["version"] = serde_json::json!(3),
            "acceptance_version" => value["entries"]["a"]["version"] = serde_json::json!(2),
            "unknown_id" => value["entries"]["a"]["accepted"] = serde_json::json!(["missing"]),
            "failure" => {
                value["entries"]["a"]["revision"]["failures"] = serde_json::json!(["failed"]);
            }
            "duplicate_document" => value["entries"]["b"] = value["entries"]["a"].clone(),
            _ => {
                value["entries"]["a"]["revision"]["evaluations"][0]["complete"] =
                    serde_json::json!(false);
            }
        }
        let invalid: Baseline = serde_json::from_value(value).unwrap();
        assert!(invalid.diff(&Baseline::empty()).is_err(), "{case}");
        assert!(Baseline::empty().diff(&invalid).is_err(), "{case}");
    }
}

#[test]
fn upgrade_keeps_new_and_ambiguous_findings_visible_across_files() {
    fn batch(upgraded: bool) -> Baseline {
        let mut result = Baseline::empty();
        for path in ["a", "b", "duplicate", "stable", "edited"] {
            let mut doc = match (path, upgraded) {
                ("duplicate", false) => revision("before", &["copy", "copy"]),
                ("duplicate", true) => revision("after", &["copy"]),
                ("edited", true) => revision("after", &["keep", "new"]),
                _ => revision("before", &["keep"]),
            };
            doc.document.id = path.into();
            if upgraded && matches!(path, "a" | "b") {
                doc.evaluations[0].semantics = "opaque".into();
                doc.occurrences[0].evaluation = doc.evaluations[0].clone();
            }
            let ids = doc.occurrences.iter().map(|item| item.id.clone()).collect();
            result.insert_revision(path, doc, ids).unwrap();
        }
        result
    }
    let diff = batch(false).diff(&batch(true)).unwrap();
    let rule = &diff.rules[0];
    assert_eq!(rule.affected_files, 4);
    assert_eq!(rule.groups, [0, 1, 2, 3]);
    assert_eq!(
        (
            rule.counts.added,
            rule.counts.removed,
            rule.counts.unchanged
        ),
        (4, 4, 2)
    );
    assert_eq!(rule.observations[&Observation::IdentityChanged], 4);
    assert_eq!(rule.observations[&Observation::CauseUnknown], 8);
    assert_eq!(diff.groups[2].added[0].correspondence.candidates.len(), 2);
    let addition = &diff.groups[3].added[0];
    assert_eq!(addition.occurrence.anchors[0].text, "new");
    assert_eq!(addition.correspondence.state, State::Unmatched);
    assert!(addition.observations.contains(&Observation::SourceChanged));
}

#[test]
fn published_worker_digests_do_not_identify_the_cause() {
    let new = Baseline::from_json(include_str!("fixtures/baseline-0.12.json")).unwrap();
    for (source, kept) in [
        (include_str!("fixtures/baseline-0.11.json"), 1),
        (include_str!("fixtures/baseline-fields-0.11.json"), 0),
    ] {
        let diff = Baseline::from_json(source).unwrap().diff(&new).unwrap();
        assert_eq!(diff.counts.unchanged, kept);
        assert_eq!(diff.rules[1].rule, "phrases/avoid");
        let worker = &diff.groups[diff.rules[1].groups[0]];
        assert_eq!(
            worker.added[0].observations,
            [Observation::CauseUnknown, Observation::IdentityChanged]
        );
        assert_eq!(worker.removed[0].observations, worker.added[0].observations);
    }
}

#[test]
fn model_comment_cannot_supply_missing_provenance() {
    let mut prior = revision("same", &["keep"]);
    prior.occurrences[0].message.clear();
    let mut current = prior.clone();
    current.occurrences[0].message = "The model changed".into();
    current.occurrences[0].anchors[0].occurrences = 0;
    current.occurrences[0].positions.clear();
    let old = baseline("a", prior, &[0]);
    let diff = old.diff(&baseline("a", current, &[0])).unwrap();
    let change = &diff.groups[0].added[0];
    assert_eq!(change.observations, [Observation::CauseUnknown]);
    assert_eq!(change.occurrence.message, "The model changed");
    assert_eq!(diff.groups[0].removed[0].occurrence.message, "");
}

#[test]
fn empty_fields_on_a_check_without_findings_do_not_establish_changes() {
    let source = include_str!("fixtures/baseline-0.12.json");
    let old = Baseline::from_json(source).unwrap();
    let mut data: serde_json::Value = serde_json::from_str(source).unwrap();
    let entry = &mut data["entries"]["a.md"];
    entry["accepted"].as_array_mut().unwrap().remove(0);
    let revision = &mut entry["revision"];
    revision["occurrences"].as_array_mut().unwrap().remove(0);
    for field in ["semantics", "scope", "extraction"] {
        revision["evaluations"][0][field] = serde_json::json!("");
    }
    let new = Baseline::from_json(&data.to_string()).unwrap();
    let diff = old.diff(&new).unwrap();
    assert_eq!(diff.counts.unchanged, 1);
    let worker = &diff.groups[1];
    assert_eq!(worker.rule, "phrases/avoid");
    assert_eq!(worker.removed[0].observations, [Observation::CauseUnknown]);
}
