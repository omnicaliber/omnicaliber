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

const SKILL: &str = "---\nname: example\ndescription: Check a file.\n---\nSee `src/lib.rs`.\n";

const CASE: &str =
    "{\"name\":\"case-1\",\"text\":\"Deliberately wrong terminology.\",\"violation\":true}\n";

/// Repository files that the script and the configuration read.
const COPIED: &[(&str, &str)] = &[
    (
        "scripts/adr_inventory.py",
        include_str!("../../scripts/adr_inventory.py"),
    ),
    (
        "scripts/benchmark_site.py",
        "import sys\nsys.exit(sys.argv[1:] != ['--check'])\n",
    ),
    (
        "examples/adr-numbering.json",
        include_str!("../../examples/adr-numbering.json"),
    ),
    (
        "scripts/project.cases.json",
        include_str!("../../scripts/project.cases.json"),
    ),
    (
        "examples/budget.json5",
        include_str!("../../examples/budget.json5"),
    ),
    (
        "examples/docs/glossary/policy.json",
        include_str!("../../examples/docs/glossary/policy.json"),
    ),
    (
        "examples/docs/unslop/policy.json",
        include_str!("../../examples/docs/unslop/policy.json"),
    ),
    (
        "docs-site/src/content/docs/reference/terms.md",
        "---\ndocumentation-type: reference\ntitle: Terms\ndescription: Project terms.\n---\nA ruleset lists the rules to run.\n",
    ),
    (
        "docs/requirements/rules.md",
        "---\nvisibility: internal\n---\nWe added a check for duplicate names.\n",
    ),
    (
        "examples/docs/frontmatter/omnicaliber.json",
        include_str!("../../examples/docs/frontmatter/omnicaliber.json"),
    ),
    (
        "examples/docs/frontmatter/suite.json",
        include_str!("../../examples/docs/frontmatter/suite.json"),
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
    (
        "playground/src/samples.ts",
        "const syncExamples = {'sync-code': []};\nconst nameSamples = {'names-registry': []};\n",
    ),
    (
        "playground/tests/sync.spec.js",
        "await page.locator('#examples').selectOption('sync-code');\nconst names = [\n['names-registry']\n];\n",
    ),
    ("ci-versions.txt", "nodejs 24.1.0\nbun 1.3.0\n"),
    (
        ".github/workflows/runtimes.yml",
        r#"name: Set up runtimes
jobs:
  runtimes:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/setup-node@v7
        with:
          node-version: "24.1.0"
      - uses: oven-sh/setup-bun@v2
        with:
          bun-version: "1.3.0"
"#,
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

fn write_decision(root: &Path, path: &str, header: &str) {
    let sections = "\n## Context\n\n## Decision\n\n## Consequences\n";
    write(root, path, &format!("{header}{sections}"));
}

fn run(root: &Path) -> Output {
    run_with_build_exit(root, 0)
}

fn run_with_build_exit(root: &Path, build_exit: u8) -> Output {
    let mut paths = vec![root.join("bin")];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    Command::new("python3")
        .args([
            "-c",
            r#"
import os, signal, subprocess, sys
with subprocess.Popen(sys.argv[1:], start_new_session=True) as script:
    try:
        sys.exit(script.wait(timeout=60))
    except subprocess.TimeoutExpired:
        os.killpg(script.pid, signal.SIGKILL)
        sys.exit("lint-self.sh exceeded 60 seconds")
"#,
            "bash",
        ])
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
    write_decision(
        &root,
        "docs/decisions/0001-example.md",
        "---\nstatus: accepted\ndate: 2026-12-01\nvisibility: internal\n---\n\n# 0001: Example decision\n",
    );
    write(&root, "README.md", "Project documentation.\n");
    write(&root, "src/lib.rs", "// A comment.\nfn example() {}\n");
    write(&root, ".agents/skills/example/SKILL.md", SKILL);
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
    for dir in ["javascript", "obsidian", "playground"] {
        let package = if dir == "playground" {
            "@playwright/test"
        } else {
            "playwright"
        };
        write(
            &root,
            &format!("{dir}/package.json"),
            &format!(r#"{{"devDependencies":{{"{package}":"1.2.3"}}}}"#),
        );
    }
    write(&root, "playground/sample.wav", "not audio");
    root
}

#[test]
fn self_lint_detects_missing_comparison_files_when_neither_runs() {
    let root = fixture("missing-comparison");
    let paths = ["playground/src/samples.ts", "playground/tests/sync.spec.js"];
    for path in paths {
        fs::remove_file(root.join(path)).unwrap();
    }
    let output = run(&root);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let errors = String::from_utf8_lossy(&output.stderr);
    for path in paths {
        assert!(
            errors
                .lines()
                .any(|line| line.contains("omnicaliber/name-sets") && line.contains(path)),
            "{errors}"
        );
    }
    fs::remove_dir_all(root).unwrap();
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
    write(&root, skill, &format!("{SKILL}Skill—text.\n"));
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains(skill));
    write(&root, skill, SKILL);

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
    assert!(diagnostics.contains("omnicaliber/front-matter-schema"));
    write(
        &root,
        "docs-site/src/content/docs/reference/new-page.md",
        "---\ndocumentation-type: reference\ntitle: Local checks\ndescription: Check files.\n---\nThis page describes local checks.\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    let output = run_with_build_exit(&root, 37);
    assert_eq!(output.status.code(), Some(37), "{output:?}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn self_lint_checks_authored_content_and_keeps_evaluation_examples() {
    let root = fixture("authored");
    let cases = "examples/logical-fallacies-cases.jsonl";
    let catalog = "docs-site/src/content/docs/reference/rules.md";
    write(
        &root,
        catalog,
        "---\ntitle: Rules\ndescription: Rule examples.\n---\nAn example {{token}}.\n",
    );
    write(
        &root,
        cases,
        r#"{"name":"clean","text":"A near miss.","expected":[]}"#,
    );
    write(&root, "src/lib.rs", "// TODO(2099-01-01): Review this.\n");
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    write(
        &root,
        ".agents/skills/example/SKILL.md",
        "---\nname: example\n---\nSee `src/gone.rs`.\n",
    );
    write(&root, "README.md", "Check the rule set for {{name}}.\n");
    write(&root, "src/lib.rs", "// TODO(2000-01-01): Review this.\n");
    write(
        &root,
        cases,
        r#"{"name":"duplicate","text":"An example.","expected":["a","a"]}"#,
    );
    write(
        &root,
        "playground/index.html",
        &format!(
            r##"<title>{}</title><meta name="description" content="{}"><img src="a.png"><a href="#">Link</a>"##,
            "a".repeat(61),
            "b".repeat(161)
        ),
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "local:src/gone.rs",
        "omnicaliber/front-matter-schema",
        "omnicaliber/preferred-terms",
        "omnicaliber/prose-placeholder",
        "omnicaliber/todo-date",
        "omnicaliber/json-schema",
        "omnicaliber/html-title-length",
        "omnicaliber/html-description-length",
        "omnicaliber/html-img-alt",
        "omnicaliber/html-placeholder-link",
    ] {
        assert!(diagnostics.contains(expected), "{diagnostics}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn self_lint_checks_browser_tools_across_manifests() {
    let root = fixture("tools");
    write(
        &root,
        "obsidian/package.json",
        r#"{"devDependencies":{"playwright":"1.2.4","typescript":"^7.0.0"}}"#,
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let findings = String::from_utf8_lossy(&output.stdout);
    assert!(findings.contains("Playwright pins differ"), "{output:?}");
    assert!(findings.contains("Pin typescript"), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Cannot compare typescript"),
        "{output:?}"
    );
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
    write_decision(
        &root,
        "docs/decisions/0002-replacement.md",
        "---\nstatus: accepted\ndate: 2026-12-02\nvisibility: internal\n---\n\n# 0002: Replacement\n",
    );
    write_decision(
        &root,
        "docs/decisions/0001-example.md",
        "---\nstatus: superseded\ndate: 2026-12-01\nsuperseded_by: 0002\nvisibility: internal\n---\n\n# 0001: Example decision\n",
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
    write_decision(
        &root,
        "docs/decisions/0001-example.md",
        "---\ndate: 2026-12-01\nsuperseded_by: 0002\nvisibility: internal\n---\n\n# 0001: Example decision\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/front-matter-schema"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn self_lint_checks_spec_references_and_decision_metadata() {
    let root = fixture("specs");
    write(
        &root,
        "docs/requirements/check.md",
        "---\nvisibility: internal\n---\n\n[ADR 0001](../decisions/0001-example.md) and [ADR-0001](../decisions/0001-example.md). See `src/lib.rs`.\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    write(
        &root,
        "docs/requirements/check.md",
        "---\nvisibility: internal\n---\n\nADR 0098 and ADR-0099. See `src/missing.rs`.\n",
    );
    write_decision(
        &root,
        "docs/decisions/0002-other.md",
        "---\nstatus: accepted\ndate: 2026-12-02\nvisibility: internal\n---\n\n# 0002: Other\n",
    );
    write(
        &root,
        "AGENTS.md",
        "[Missing](README.md#absent) [ADR 0001](docs/decisions/0002-other.md) [ADR-0002](README.md)\n",
    );
    write_decision(
        &root,
        "docs/decisions/0001-example.md",
        "---\nvisibility: internal\nstatus: typo\ndate: 2026-02-31\n---\n",
    );
    let output = run(&root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostics = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "local:adr:0098",
        "local:adr:0099",
        "local:src/missing.rs",
        "reference fragment does not exist",
        "omnicaliber/link-text-matches-destination: adr link text names 0001, but docs/decisions/0002-other.md defines 0002",
        "adr link text names 0002, but README.md does not match the expected file pattern",
        "/status:",
        "/date:",
    ] {
        assert!(diagnostics.contains(expected), "{diagnostics}");
    }
    fs::remove_dir_all(root).unwrap();
}
