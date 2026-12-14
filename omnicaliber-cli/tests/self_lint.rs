//! Exercise the repository's self-lint inventory and real Rust CLI together.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const CASE: &str =
    "{\"name\":\"case-1\",\"text\":\"Deliberately wrong terminology.\",\"violation\":true}\n";

/// Repository files that the script and the configuration read.
const COPIED: &[(&str, &str)] = &[
    (
        "scripts/adr_inventory.py",
        include_str!("../../scripts/adr_inventory.py"),
    ),
    (
        "examples/adr-numbering.json",
        include_str!("../../examples/adr-numbering.json"),
    ),
    (
        "omnicaliber-project.json",
        include_str!("../../omnicaliber-project.json"),
    ),
    (
        "examples/file-sets/project.json",
        include_str!("../../examples/file-sets/project.json"),
    ),
    (
        "examples/file-sets/rules.py",
        include_str!("../../examples/file-sets/rules.py"),
    ),
    ("pyproject.toml", include_str!("../../pyproject.toml")),
    ("uv.lock", include_str!("../../uv.lock")),
    (".python-version", include_str!("../../.python-version")),
];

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
        // The plugin's script looks for the SDK beside it, and the fixture has none.
        .env(
            "PYTHONPATH",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../python"),
        )
        .env("SELF_LINT_TEST_BINARY", env!("CARGO_BIN_EXE_omnicaliber"))
        .env("SELF_LINT_TEST_BUILD_EXIT", build_exit.to_string())
        .output()
        .unwrap()
}

fn fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("lint-self-{name}-{}", std::process::id()));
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
        "omnicaliber.json5",
        include_str!("../../omnicaliber.json5"),
    );
    write(&root, "lint-baseline.json", r#"{"version":4,"entries":{}}"#);
    // Use the already compiled CLI so this integration test cannot recursively lock Cargo.
    fs::create_dir_all(root.join("bin")).unwrap();
    common::write_executable(
        &root.join("bin/cargo"),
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
    for (path, source) in COPIED {
        write(&root, path, source);
    }
    write(
        &root,
        "docs/decisions/0001-example.md",
        "---\nvisibility: internal\n---\n\n# Example decision\n",
    );
    write(&root, "README.md", "Project documentation.\n");
    write(&root, "src/lib.rs", "// A comment.\nfn example() {}\n");
    write(&root, ".agents/skills/example/SKILL.md", "Skill text.\n");
    write(
        &root,
        "schemas/project schema.json",
        r#"{"title":"Project","description":"A schema.","pattern":"literal—pattern"}"#,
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
        "javascript/tests/negative.md",
        "python/tests/negative.md",
        "ignored.md",
    ] {
        write(&root, path, "intentionally—invalid\n");
    }
    write(&root, ".gitignore", "/ignored.md\n");
    // Discovery also finds files that self-lint has no prose rules or no
    // baseline support for. Neither may stop the run.
    write(
        &root,
        "package.json",
        r#"{"description":"Unselected—field."}"#,
    );
    write(&root, "playground/sample.wav", "not audio");
    root
}

#[test]
fn self_lint_checks_project_fields_and_dataset_without_linting_negative_fixtures() {
    let root = fixture("inventory");
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    write(
        &root,
        "schemas/project schema.json",
        r#"{"title":"Project","description":"A schema—description."}"#,
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("schemas/project schema.json"));
    assert!(diagnostics.contains("field \"/description\""));
    write(
        &root,
        "schemas/project schema.json",
        r#"{"title":"Project","description":"A schema."}"#,
    );

    let repeated = "// Read the whole file before the checks start.\n";
    for comment in ["// A comment—here.\n", &format!("{repeated}{repeated}")] {
        write(&root, "src/lib.rs", comment);
        let output = run(&root);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("src/lib.rs"));
    }
    write(&root, "src/lib.rs", "// A comment.\nfn example() {}\n");

    let skill = ".agents/skills/example/SKILL.md";
    write(&root, skill, "Skill—text.\n");
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains(skill));
    write(&root, skill, "Skill text.\n");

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
    assert!(diagnostics.contains("record \"case-1\", field \"/violation\""));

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

#[test]
fn self_lint_compares_action_versions_across_workflows_and_mirror_templates() {
    let root = fixture("versions");
    write(
        &root,
        ".github/workflows/check.yml",
        "name: Check project\njobs:\n  lint:\n    steps:\n      - uses: actions/checkout@v5\n",
    );
    let template = "scripts/publication/workflows/ci.yml";
    for (version, expected) in [("v4", 1), ("v5", 0)] {
        let uses = format!("      - uses: actions/checkout@{version}\n");
        write(
            &root,
            template,
            &format!("name: Check mirror\njobs:\n  lint:\n    steps:\n{uses}"),
        );
        let output = run(&root);
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        let reported =
            String::from_utf8_lossy(&output.stdout).contains("project/one-action-version");
        assert_eq!(reported, expected == 1, "{output:?}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn self_lint_reports_links_to_wholly_superseded_records() {
    let root = fixture("supersession");
    write(
        &root,
        "docs/decisions/0002-replacement.md",
        "---\nvisibility: internal\n---\n\n# Replacement\n",
    );
    write(
        &root,
        "docs/decisions/0001-example.md",
        "---\nstatus: superseded\nsuperseded_by: 0002\nvisibility: internal\n---\n\n# Example decision\n",
    );
    write(
        &root,
        "README.md",
        "See [the decision](docs/decisions/0001-example.md).\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    assert!(diagnostics.contains("README.md"), "{diagnostics}");
    assert!(diagnostics.contains(
        "omnicaliber/stale-adr-reference: reference to superseded docs/decisions/0001-example.md; current is docs/decisions/0002-replacement.md"
    ), "{diagnostics}");
    write(
        &root,
        "README.md",
        "See [the decision](docs/decisions/0002-replacement.md).\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // The record schema keeps the status and the replacement field together.
    write(
        &root,
        "docs/decisions/0001-example.md",
        "---\nsuperseded_by: 0002\nvisibility: internal\n---\n\n# Example decision\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/front-matter-schema"));
    fs::remove_dir_all(root).unwrap();
}
