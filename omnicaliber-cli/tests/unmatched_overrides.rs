//! A whole-project run names the overrides that match none of its files.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    path::Path,
    process::{Command, Stdio},
};

const FLAG: &str = "--error-on-unmatched-overrides";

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
         {files: ['docs/old/**'], exclude: ['docs/old'], rules: {}}",
    );
    let expected = "\
overrides[1] applies to no checked file: \"nope/**\" matches no file
overrides[2] has unmatched patterns: \"old-docs/**\" matches no file
overrides[3] applies to no checked file: \"build/**\" matches only files that this run skips, such as build/c.md; \"vendor/*.md\" matches only files that this run skips, such as vendor/d.md
overrides[4] applies to no checked file: \"docs/old/**\" matches no checked file that the override's `exclude` leaves in
";
    let (code, out, error) = run(directory.path(), &["."]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(error, expected);
    assert!(out.contains("docs/a.md:"), "{out}");

    // `describe` resolves the same overrides, and its document stays valid.
    let (code, out, error) = run(directory.path(), &["describe", "."]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(error, expected);
    serde_json::from_str::<serde_json::Value>(&out).unwrap();
}

#[test]
fn only_inputs_that_contain_the_project_are_evidence() {
    let directory = project("{files: ['nope/**'], rules: {}}");
    let root = directory.path();
    for args in [
        &["docs/a.md"][..],
        &["docs"],
        &["**/*.md"],
        &["describe"],
        &["describe", "docs"],
    ] {
        assert_eq!(run(root, args).2, "", "{args:?}");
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

    // Passing would claim a check that a partial run can't make.
    let (code, out, error) = run(current.path(), &[FLAG, "docs"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(error.contains("requires a directory input"), "{error}");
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
        error.contains("\"linked/**\" matches no checked file\n"),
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
