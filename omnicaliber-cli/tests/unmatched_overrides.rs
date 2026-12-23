//! A whole-project run names the overrides that match none of its files.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};

const FLAG: &str = "--error-on=unmatched-override";

fn project(overrides: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for path in ["docs/a.md", "docs/old/b.md", "build/c.md", "vendor/d.md"] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a\u{2014}b").unwrap();
    }
    std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
    std::fs::write(
        root.join("omnicaliber.json5"),
        format!(
            "{{exclude: ['vendor'], rules: {{'omnicaliber/no-em-dash': {{}}}}, overrides: [{overrides}]}}"
        ),
    )
    .unwrap();
    directory
}

/// The exit status, standard output, and standard error.
fn run(directory: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    invoke(directory, &[&["check"][..], args].concat())
}

fn invoke(directory: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(directory)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn names_each_unmatched_pattern_and_why() {
    let directory = project(
        "{files: ['docs/**'], rules: {}},
         {files: ['nope/**'], rules: {}},
         {files: ['docs/**', 'old-docs/**'], rules: {}},
         {files: ['build/**', 'vendor/*.md'], rules: {}},
         {files: ['{docs/old,build}/**'], exclude: ['docs/old'], rules: {}}",
    );
    let expected = "\
overrides[1] applies to no eligible project path: \"nope/**\" matches no file
overrides[2] has unmatched patterns: \"old-docs/**\" matches no file
overrides[3] applies to no eligible project path: \"build/**\" matches only files that this run skips, such as build/c.md; \"vendor/*.md\" matches only files that this run skips, such as vendor/d.md
overrides[4] applies to no eligible project path: \"{docs/old,build}/**\" has no eligible match after the override's `exclude`
";
    let (code, out, error) = run(directory.path(), &["."]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(error, expected);
    assert!(out.contains("docs/a.md:"), "{out}");

    // `describe` resolves the same overrides, and its document stays valid.
    let (code, out, error) = invoke(directory.path(), &["describe", "."]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(error, expected);
    serde_json::from_str::<serde_json::Value>(&out).unwrap();
}

#[test]
fn focused_runs_skip_override_warnings_by_default() {
    let directory = project("{files: ['nope/**'], rules: {}}");
    let root = directory.path();
    for args in [
        &["check", "docs/a.md"][..],
        &["check", "docs"],
        &["check", "**/*.md"],
        &["describe"],
        &["describe", "docs"],
    ] {
        assert_eq!(invoke(root, args).2, "", "{args:?}");
    }
    // From a subdirectory, `..` is the project.
    let (_, _, error) = run(
        &root.join("docs"),
        &["--config", "../omnicaliber.json5", ".."],
    );
    assert!(error.contains("\"nope/**\" matches no file"), "{error}");
    // A parent of the project contains it.
    let parent = tempfile::tempdir().unwrap();
    let nested = parent.path().join("project");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(nested.join("a.md"), "Text.").unwrap();
    std::fs::copy(root.join("omnicaliber.json5"), nested.join("c.json5")).unwrap();
    let (_, _, error) = run(parent.path(), &["--config", "project/c.json5", "."]);
    assert!(error.contains("\"nope/**\" matches no file"), "{error}");
}

#[test]
fn flag_fails_the_run_after_reporting_findings() {
    let stale = project("{files: ['docs/**', 'nope/**'], rules: {}}");
    let (code, out, error) = run(stale.path(), &[FLAG, "."]);
    assert_eq!(code, Some(2), "{error}");
    assert!(out.contains("docs/a.md:"), "{out}");
    assert!(error.contains("\"nope/**\""), "{error}");

    let current = project("{files: ['docs/**'], rules: {}}");
    let (code, _, error) = run(current.path(), &[FLAG, "."]);
    assert_eq!((code, error.as_str()), (Some(0), ""));

    // Overrides never apply to stdin, so it can't make a pattern match.
    let stdin = project("{files: ['-', 'nope'], rules: {}}");
    let (code, _, error) = run(stdin.path(), &[FLAG, ".", "-"]);
    assert_eq!(code, Some(2), "{error}");
    assert!(error.contains("\"-\" matches no file; \"nope\""), "{error}");

    assert_eq!(run(current.path(), &[FLAG, "docs"]).0, Some(0));
    assert_eq!(run(current.path(), &[FLAG, "--watch", "."]).0, Some(2));
}

/// Discovery doesn't follow links, so it can't rule out a match behind one.
#[cfg(unix)]
#[test]
fn a_linked_directory_leaves_the_reason_open() {
    let directory = project("{files: ['linked/**'], rules: {}}, {files: ['nope/**'], rules: {}}");
    std::os::unix::fs::symlink("docs", directory.path().join("linked")).unwrap();
    let (_, _, error) = run(directory.path(), &["."]);
    assert!(
        error.contains("\"linked/**\" matches no eligible project path\n"),
        "{error}"
    );
    assert!(error.contains("\"nope/**\" matches no file\n"), "{error}");

    // The configuration's own directory can be a link.
    let parent = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(directory.path(), parent.path().join("project")).unwrap();
    let root = parent.path().join("project");
    let config = root.join("omnicaliber.json5");
    let (_, _, error) = run(&root, &["--config", config.to_str().unwrap(), "."]);
    assert!(error.contains("\"nope/**\" matches no file\n"), "{error}");
}

fn document(directory: &Path, format: &str, args: &[&str]) -> (Option<i32>, Value) {
    let (code, out, error) = run(directory, &[&["--output-format", format], args].concat());
    let document = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{error}"));
    (code, document)
}

/// A stale override beside a clean check, so only the override can fail the run.
fn clean_project() -> tempfile::TempDir {
    let directory = project("{files: ['docs/**', 'nope/**', 'build/**'], rules: {}}");
    for path in ["docs/a.md", "docs/old/b.md"] {
        std::fs::write(directory.path().join(path), "Text.").unwrap();
    }
    directory
}

#[test]
fn json_names_each_pattern_and_the_outcome() {
    let directory = clean_project();
    for (args, code, outcome, level) in [
        (&["."][..], 0, "succeeded", "warning"),
        (&[FLAG, "."], 2, "failed", "error"),
    ] {
        let (status, report) = document(directory.path(), "json", args);
        assert_eq!(status, Some(code));
        assert_eq!(
            report["command"],
            json!({"outcome": outcome, "notifications": [
                {"level": level, "kind": "unmatched_override", "override": 0, "applies": true,
                    "pattern": "nope/**", "reason": "matches no file",
                    "message": "overrides[0]: \"nope/**\" matches no file"},
                {"level": level, "kind": "unmatched_override", "override": 0, "applies": true,
                    "pattern": "build/**",
                    "reason": "matches only files that this run skips, such as build/c.md",
                    "message": "overrides[0]: \"build/**\" matches only files that this run skips, such as build/c.md"},
            ]})
        );
        // The checks themselves passed.
        assert_eq!(
            (&report["completion"], &report["gate"]),
            (&json!("complete"), &json!("clean"))
        );
    }
}

#[test]
fn sarif_names_each_pattern_and_the_outcome() {
    let directory = clean_project();
    for (args, code, level) in [(&["."][..], 0, "warning"), (&[FLAG, "."], 2, "error")] {
        let (status, log) = document(directory.path(), "sarif", args);
        assert_eq!(status, Some(code));
        let invocation = &log["runs"][0]["invocations"][0];
        assert_eq!(invocation["executionSuccessful"], code == 0);
        assert_eq!(invocation["toolExecutionNotifications"], json!([]));
        let notifications = invocation["toolConfigurationNotifications"]
            .as_array()
            .unwrap();
        assert_eq!(notifications.len(), 2);
        assert_eq!(
            notifications[0],
            json!({"level": level, "descriptor": {"id": "unmatched_override"},
                "message": {"text": "overrides[0]: \"nope/**\" matches no file"},
                "properties": {"override": 0, "applies": true, "pattern": "nope/**",
                    "reason": "matches no file"}})
        );
    }
}

#[test]
fn the_outcome_covers_every_status_2_and_no_findings() {
    let stale = project("{files: ['nope/**'], rules: {}}");
    let root = stale.path();
    // Blocking findings are what the command was asked to look for.
    std::fs::write(
        root.join("strict.json5"),
        "{rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}",
    )
    .unwrap();
    let (code, report) = document(root, "json", &["--config", "strict.json5", "docs/a.md"]);
    assert_eq!((code, &report["gate"]), (Some(1), &json!("findings")));
    assert_eq!(
        report["command"],
        json!({"outcome": "succeeded", "notifications": []})
    );

    // The option fails the command, but the baseline is still written.
    let baseline = root.join("accepted.json");
    let (code, report) = document(
        root,
        "json",
        &[FLAG, "--write-baseline", "accepted.json", "."],
    );
    assert_eq!(code, Some(2));
    assert_eq!(report["command"]["outcome"], "failed");
    assert!(baseline.exists());
    std::fs::remove_file(&baseline).unwrap();

    // A failed check fails the command too, and leaves no baseline.
    let (code, report) = document(
        root,
        "json",
        &["--write-baseline", "accepted.json", "docs/a.md", "gone.md"],
    );
    assert_eq!((code, &report["gate"]), (Some(2), &json!("error")));
    assert_eq!(report["command"]["outcome"], "failed");
    let notification = &report["command"]["notifications"][0];
    assert_eq!(notification["kind"], "baseline_not_generated");
    assert!(!baseline.exists());
}

#[test]
fn focused_inventory_counts_unchanged_files_without_linting_them() {
    let directory = project("{files: ['docs/old/**'], rules: {}}");
    let root = directory.path();
    std::fs::write(root.join("docs/a.md"), "Clean.").unwrap();
    for args in [
        &[FLAG, "docs/a.md"][..],
        &[FLAG, "--pre-commit", "--force-exclude", "--", "docs/a.md"],
    ] {
        let (status, report) = document(root, "json", args);
        assert_eq!(status, Some(0), "{report}");
        assert_eq!(report["artifacts"].as_array().unwrap().len(), 1);
    }
    std::fs::remove_file(root.join("docs/old/b.md")).unwrap();
    let (status, report) = document(root, "json", &[FLAG, "docs/a.md"]);
    assert_eq!(status, Some(2));
    assert_eq!(
        report["command"]["notifications"][0]["kind"],
        "unmatched_override"
    );
    std::fs::write(root.join("docs/a.md"), "a—b").unwrap();
    std::fs::write(root.join("docs/old/.ignore"), "[z-a]\n").unwrap();
    let (status, report) = document(root, "json", &[FLAG, "docs/a.md"]);
    assert_eq!(status, Some(2));
    let notes = report["command"]["notifications"].as_array().unwrap();
    assert!(
        notes.iter().any(|n| n["kind"] == "discovery_error"),
        "{report}"
    );
    assert!(notes.iter().all(|n| n["kind"] != "unmatched_override"));
    assert_eq!(
        report["artifacts"][0]["findings"].as_array().unwrap().len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn focused_inventory_reports_each_skipped_link_once() {
    let directory = project("{files: ['docs/link.md'], rules: {}}");
    let root = directory.path();
    std::os::unix::fs::symlink("a.md", root.join("docs/link.md")).unwrap();
    let flags = [FLAG, "--error-on=skipped-symlink"];
    let absolute = root.canonicalize().unwrap().join("docs");
    for input in ["docs/a.md", "docs", absolute.to_str().unwrap()] {
        let (code, report) = document(root, "json", &[flags[0], flags[1], input]);
        assert_eq!(code, Some(2));
        let notes = &report["command"]["notifications"];
        let notes = notes.as_array().unwrap();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().any(|n| n["kind"] == "unmatched_override"));
        let link = notes
            .iter()
            .find(|n| n["kind"] == "skipped_symlink")
            .unwrap();
        assert_eq!(
            root.canonicalize()
                .unwrap()
                .join(link["path"].as_str().unwrap()),
            absolute.join("link.md")
        );
    }
    let (code, _, error) = run(root, &[flags[0], flags[1], "docs/link.md"]);
    assert_eq!(code, Some(0), "{error}");
}
