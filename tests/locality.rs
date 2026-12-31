//! Incremental results must agree with a fresh full run, including source locations.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use common::{Primary, lint};
use omnicaliber_core::{
    artifacts::markdown::Document, execution::incremental::IncrementalLint, rules::Locality,
};

fn check(old: &str, new: &str, diff: Option<&str>) -> IncrementalLint {
    let rules = vec![
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::frequency(100.0).unwrap(),
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
    ];
    let mut runner = IncrementalLint::new(rules.clone()).unwrap();
    common::findings(runner.lint(&Document::parse(old), None)).unwrap();
    let document = Document::parse(new);
    let actual = common::findings(runner.lint(&document, diff)).unwrap();
    let expected = lint(&document, &rules).unwrap();
    assert_eq!(
        format!("{actual:?}"),
        format!("{expected:?}"),
        "{old:?} -> {new:?}"
    );
    runner
}

#[test]
fn locality_is_a_dependency_contract() {
    assert_eq!(
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})).locality(),
        Locality::Occurrence
    );
    assert_eq!(
        common::frequency(1.0).unwrap().locality(),
        Locality::Document
    );
    assert_eq!(
        common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})).locality(),
        Locality::Document
    );
    assert!(
        IncrementalLint::new(vec![common::rule(
            "omnicaliber/unslop-decision-model",
            serde_json::json!({})
        )])
        .is_err()
    );
}

/// Every rule whose result another file can change. A rule whose stage receives
/// other files can't register without `Project`; see `tests/registry.rs`.
#[test]
fn rules_that_depend_on_other_files_declare_project() {
    let project: Vec<_> = common::registry()
        .definitions()
        .map(omnicaliber_core::rule_definition::Descriptor::metadata)
        .filter(|metadata| metadata.locality() == Locality::Project)
        .map(|metadata| metadata.id().to_owned())
        .collect();
    assert_eq!(
        project,
        [
            "omnicaliber/fact-check-with-approved-sources",
            "omnicaliber/image-alt-decision-model",
            "omnicaliber/link-text-matches-destination",
            "omnicaliber/name-sets",
            "omnicaliber/references-exist",
            "omnicaliber/stale-adr-reference",
            "omnicaliber/sync",
            "omnicaliber/sync-consistency",
            "omnicaliber/unused-suppression",
            "omnicaliber/valid-adr-replacement",
            "omnicaliber/version-pins",
            "omnicaliber/workflow-pins",
        ]
    );
}

#[test]
fn rules_that_need_other_files_never_enter_the_incremental_runner() {
    let links = common::rule(
        "omnicaliber/link-text-matches-destination",
        serde_json::json!({
            "patterns": [{"name":"record","label":"(?<id>.+)","destination":"(?<id>.+)"}]
        }),
    );
    assert!(IncrementalLint::new(vec![links]).is_err());
    for id in [
        "omnicaliber/image-alt-decision-model",
        "omnicaliber/references-exist",
        "omnicaliber/stale-adr-reference",
        "omnicaliber/sync",
        "omnicaliber/sync-consistency",
        "omnicaliber/valid-adr-replacement",
        "omnicaliber/version-pins",
    ] {
        let rule = common::rule(id, serde_json::json!({}));
        assert!(IncrementalLint::new(vec![rule]).is_err(), "{id}");
    }
}

#[test]
fn project_rules_rerun_in_full_on_an_unchanged_snapshot() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nclean\n";
    let rules = vec![
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule("omnicaliber/unused-suppression", serde_json::json!({})),
    ];
    let mut runner = IncrementalLint::new(rules).unwrap();
    for diff in [None, Some("")] {
        let findings = common::findings(runner.lint(&Document::parse(source), diff)).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(runner.counts().documents, 1);
    }
}

#[test]
fn shifted_findings_and_passing_checks_are_reused() {
    let runner = check(
        "a—b\n10 — 20\n",
        "intro\na—b\n10 — 20\n",
        Some("@@ -0,0 +1 @@\n+intro\n"),
    );
    assert_eq!(runner.counts().reused, 2);
    assert_eq!(runner.counts().checked, 0);
    assert_eq!(runner.counts().documents, 1);
}

#[test]
fn edits_outside_the_diagnostic_invalidate_numeric_context() {
    let runner = check(
        "1 — 2\na—b\n",
        "x — 2\na—b\n",
        Some("@@ -1 +1 @@\n-1 — 2\n+x — 2\n"),
    );
    assert_eq!(runner.counts().checked, 1);
    assert_eq!(runner.counts().reused, 1);
}

#[test]
fn deletion_recomputes_frequency_and_removes_old_findings() {
    let runner = check("a—b\nc—d\n", "c—d\n", Some("@@ -1 +0,0 @@\n-a—b\n"));
    assert_eq!(runner.counts().reused, 1);
    assert_eq!(runner.counts().documents, 1);
}

#[test]
fn invalid_missing_and_stale_diffs_fall_back() {
    for diff in [
        None,
        Some(""),
        Some("@@ broken"),
        Some("@@ -999 +1 @@"),
        Some("@@@ -1 +1 @@@"),
        Some("Binary files a and b differ"),
    ] {
        let runner = check("a—b\n", "c—d\n", diff);
        assert_eq!(runner.counts().checked, 1);
        assert_eq!(runner.counts().reused, 0);
    }
}

#[test]
fn unchanged_snapshot_reuses_all_occurrences() {
    let runner = check(
        "😀 café&mdash;tea\r\n١\u{a0}—\t٢\n",
        "😀 café&mdash;tea\r\n١\u{a0}—\t٢\n",
        Some(""),
    );
    assert_eq!(runner.counts().reused, 2);
    assert_eq!(runner.counts().checked, 0);
}

#[test]
fn git_diffs_preserve_full_run_results() {
    let directory = std::env::temp_dir().join(format!("lint-locality-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let old_path = directory.join("old.md");
    let new_path = directory.join("new.md");
    let cases = [
        ("", "a—b"),
        ("a—b", ""),
        ("a—b\n", "a—b"),
        ("—", "1—2"),
        ("1 — 2\n", "1\n— 2\n"),
        ("١\u{a0}&#8212;\t٢\r\n", "١\u{a0}&#8212;\tx\r\n"),
        ("a—b\nc—d\n", "```\na—b\nc—d\n"),
        ("```\na—b\n```\n", "\na—b\n\n"),
        (
            "a—b\n",
            "<!-- omnicaliber-disable omnicaliber/no-em-dash -->\na—b\n",
        ),
        (
            "<!-- omnicaliber-disable omnicaliber/no-em-dash -->\na—b\n",
            "a—b\n",
        ),
        ("a—b\n\nc—d\n", "c—d\n\na—b\n"),
        ("[a—b][ref]\n\n", "[a—b][ref]\n\n[ref]: /target\n"),
        ("a—b\n\nclean words here\n", "a—b\n"),
    ];
    for context in ["--unified=0", "--unified=3"] {
        for (old, new) in cases {
            std::fs::write(&old_path, old).unwrap();
            std::fs::write(&new_path, new).unwrap();
            let output = std::process::Command::new("git")
                .args([
                    "diff",
                    "--no-index",
                    "--no-ext-diff",
                    "--no-textconv",
                    context,
                    "--",
                ])
                .arg(&old_path)
                .arg(&new_path)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1));
            check(old, new, Some(std::str::from_utf8(&output.stdout).unwrap()));
        }
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parsing_mode_and_suppressions_are_current_even_with_empty_diff() {
    let source = "---\ntitle: a—b\n---\n\nbody—text\n";
    let rules = vec![common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let mut runner = IncrementalLint::new(rules.clone()).unwrap();
    common::findings(runner.lint(&Document::parse(source), None)).unwrap();
    let document = Document::parse_with_front_matter(source).unwrap();
    let actual = common::findings(runner.lint(&document, Some(""))).unwrap();
    assert_eq!(
        format!("{actual:?}"),
        format!("{:?}", lint(&document, &rules).unwrap())
    );
    assert_eq!(actual.len(), 1);
}

#[test]
fn unrelated_edit_on_same_line_reuses_occurrence() {
    let runner = check(
        "a—b old\n",
        "a—b new\n",
        Some("@@ -1 +1 @@\n-a—b old\n+a—b new\n"),
    );
    assert_eq!(runner.counts().checked, 0);
    assert_eq!(runner.counts().reused, 1);
}

#[test]
fn deleting_clean_words_can_fail_an_unchanged_frequency_anchor() {
    let old = "a—b\none two three four five six seven eight nine ten\n";
    let new = "a—b\n";
    let rules = vec![common::frequency(100.0).unwrap()];
    let mut runner = IncrementalLint::new(rules).unwrap();
    assert!(
        common::findings(runner.lint(&Document::parse(old), None))
            .unwrap()
            .is_empty()
    );
    let findings =
        common::findings(runner.lint(&Document::parse(new), Some("@@ -2 +1,0 @@\n"))).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span(), 1..4);
    assert_eq!(runner.counts().reused, 1);
    assert_eq!(runner.counts().documents, 1);
}

#[test]
fn failed_runs_preserve_the_last_successful_snapshot() {
    use rules_standard::evaluation::front_matter::JsonSchema;

    let rules = vec![
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule(
            "omnicaliber/front-matter-schema",
            serde_json::json!({"schema": (JsonSchema::new(&serde_json::json!(true)).unwrap()).source()}),
        ),
    ];
    let mut runner = IncrementalLint::new(rules).unwrap();
    common::findings(runner.lint(&Document::parse("a—b\n"), None)).unwrap();
    let counts = runner.counts();
    let failed = runner.lint(&Document::parse("---\nvalue: .nan\n---\nx—y\n"), None);
    assert_eq!(
        failed.completion(),
        omnicaliber_core::execution::run_results::Completion::Partial
    );
    let artifact = &failed.artifacts()[0];
    // The valid em-dash finding survives beside the schema rule's failure.
    assert!(
        artifact
            .findings()
            .iter()
            .any(|finding| finding.rule_id == "omnicaliber/no-em-dash")
    );
    assert!(
        artifact
            .failures()
            .iter()
            .any(|failure| failure.subject.as_str() == "omnicaliber/front-matter-schema")
    );
    assert_eq!(runner.counts(), counts);
    let findings = common::findings(runner.lint(
        &Document::parse("intro\na—b\n"),
        Some("@@ -0,0 +1 @@\n+intro\n"),
    ))
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(runner.counts().reused, 1);
    assert_eq!(runner.counts().checked, 0);
}

#[test]
fn distant_hunks_reuse_the_middle_and_rebuild_current_locations() {
    let runner = check(
        "first\na—b\nlast\n",
        "new\nfirst\na—b\nend\n",
        Some("@@ -0,0 +1 @@\n+new\n@@ -3 +4 @@\n-last\n+end\n"),
    );
    assert_eq!(runner.counts().reused, 1);
    assert_eq!(runner.counts().checked, 0);
}
