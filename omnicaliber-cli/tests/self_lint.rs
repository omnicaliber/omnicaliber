//! Exercise the repository's self-lint inventory and real Rust CLI together.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const CASE: &str =
    "{\"name\":\"case-1\",\"text\":\"Deliberately wrong terminology.\",\"violation\":true}\n";

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn run(root: &Path) -> Output {
    run_with_build_exit(root, 0)
}

fn run_with_build_exit(root: &Path, build_exit: u8) -> Output {
    let mut paths = vec![root.join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    Command::new("bash")
        .arg(root.join("scripts/lint-self.sh"))
        .current_dir(root.join("schemas"))
        .env("PATH", std::env::join_paths(paths).unwrap())
        .env("SELF_LINT_TEST_BINARY", env!("CARGO_BIN_EXE_omnicaliber"))
        .env("SELF_LINT_TEST_BUILD_EXIT", build_exit.to_string())
        .output()
        .unwrap()
}

fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!("lint-self-inventory-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "--quiet"])
            .arg(&root)
            .status()
            .unwrap()
            .success()
    );
    write(
        &root,
        "scripts/lint-self.sh",
        include_str!("../../scripts/lint-self.sh"),
    );
    write(
        &root,
        "omnicaliber.json",
        include_str!("../../omnicaliber.json"),
    );
    write(&root, "lint-baseline.json", r#"{"version":4,"entries":{}}"#);
    // Use the already compiled CLI so this integration test cannot recursively lock Cargo.
    write(
        &root,
        "bin/cargo",
        r#"#!/bin/sh
set -eu
case "$1" in
    build) exit "$SELF_LINT_TEST_BUILD_EXIT" ;;
    run) shift ;;
    *) exit 2 ;;
esac
while [ "$#" -gt 0 ] && [ "$1" != -- ]; do shift; done
[ "$#" -gt 0 ] || exit 2
shift
exec "$SELF_LINT_TEST_BINARY" "$@"
"#,
    );
    fs::set_permissions(root.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    for (path, source) in [
        (
            "scripts/adr_inventory.py",
            include_str!("../../scripts/adr_inventory.py"),
        ),
        (
            "examples/adr-numbering.json",
            include_str!("../../examples/adr-numbering.json"),
        ),
        ("pyproject.toml", include_str!("../../pyproject.toml")),
        ("uv.lock", include_str!("../../uv.lock")),
        (".python-version", include_str!("../../.python-version")),
    ] {
        write(&root, path, source);
    }
    write(
        &root,
        "docs/decisions/0001-example.md",
        "---\nvisibility: internal\n---\n\n# Example decision\n",
    );
    write(&root, "README.md", "Project documentation.\n");
    write(
        &root,
        "schemas/project schema.json",
        r#"{"description":"A schema.","pattern":"literal—pattern"}"#,
    );
    write(
        &root,
        ".github/workflows/check.yml",
        "name: Check project\njobs:\n  lint:\n    steps:\n      - name: Lint prose\n        run: echo 'literal—command'\n",
    );
    write(
        &root,
        ".pre-commit-config.yaml",
        "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: Lint project\n",
    );

    write(&root, "examples/ubiquitous-language-cases.jsonl", CASE);
    for path in [
        "examples/negative.md",
        "tests/negative.md",
        "vendor/negative.md",
        "examples/structured/negative.yaml",
        "examples/structured/negative.jsonl",
    ] {
        write(&root, path, "intentionally—invalid\n");
    }
    root
}

#[test]
fn self_lint_checks_project_fields_and_dataset_without_linting_negative_fixtures() {
    let root = fixture();
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    write(
        &root,
        "schemas/project schema.json",
        r#"{"description":"A schema—description."}"#,
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("schemas/project schema.json"));
    assert!(diagnostics.contains("\"field_pointer\":\"/description\""));
    write(
        &root,
        "schemas/project schema.json",
        r#"{"description":"A schema."}"#,
    );

    write(
        &root,
        ".github/workflows/check.yml",
        "name: Check—project\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains(".github/workflows/check.yml"));
    write(
        &root,
        ".github/workflows/check.yml",
        "name: Check project\n",
    );

    write(
        &root,
        "examples/ubiquitous-language-cases.jsonl",
        "{\"name\":\"case-1\",\"text\":\"Example—text.\",\"violation\":\"yes\"}\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("omnicaliber/no-em-dash:"));
    assert!(diagnostics.contains("omnicaliber/json-schema:"));
    assert!(diagnostics.contains("\"record_id\":\"case-1\""));
    assert!(diagnostics.contains("\"field_pointer\":\"/violation\""));

    write(
        &root,
        "examples/ubiquitous-language-cases.jsonl",
        &CASE.repeat(2),
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("duplicate record ID"));
    write(&root, "examples/ubiquitous-language-cases.jsonl", CASE);
    write(
        &root,
        "docs-site/src/content/docs/reference/new-page.md",
        "Do not wait; run.\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("documentation:"));
    assert!(diagnostics.contains("documentation-type"));
    write(
        &root,
        "docs-site/src/content/docs/reference/new-page.md",
        "---\ndocumentation-type: reference\n---\nThis page describes local checks.\n",
    );
    // Restore the dataset before checking the corrected documentation.
    write(&root, "examples/ubiquitous-language-cases.jsonl", CASE);
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = run_with_build_exit(&root, 37);
    assert_eq!(output.status.code(), Some(37), "{output:?}");
    fs::remove_dir_all(root).unwrap();
}
