//! Rule-testing harness contract (ADR 0012), run over the shipped case suites.
//! The same suites exercise a Python, a Rust, and a JavaScript worker to prove
//! one host-side driver covers every rule language.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::execution::harness::Suite;
use omnicaliber_core::plugins::Cancellation;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins")
}

async fn run_suite(file: &str) -> omnicaliber_core::execution::harness::SuiteOutcome {
    Suite::load(&examples().join(file))
        .unwrap()
        .run(common::registry(), None, &Cancellation::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn python_suite_passes_every_case() {
    let outcome = run_suite("phrases.cases.json").await;
    assert!(outcome.passed(), "{:?}", outcome.cases);
    assert_eq!(outcome.cases.len(), 5);
    let owners = run_suite("python-owner.cases.json").await;
    assert!(owners.passed(), "{:?}", owners.cases);
}

#[tokio::test]
async fn both_file_set_examples_pass_in_one_suite() {
    let outcome = run_suite("../file-sets/rules.cases.json").await;
    assert!(outcome.passed(), "{:?}", outcome.cases);
}

#[tokio::test]
async fn python_fix_suite_applies_safe_fixes() {
    // Exercises the full fix path (ADR 0018): the worker declares a safe fix, the
    // protocol carries it, the host remaps edits to source spans, and the engine
    // applies them to a fixed point. The suite's `fixed` cases assert the output.
    let outcome = run_suite("phrases-fix.cases.json").await;
    assert!(outcome.passed(), "{:?}", outcome.cases);
}

#[tokio::test]
async fn rust_suite_passes_every_case() {
    // rust-policy.json runs the compiled example worker at a debug path; CI
    // builds it with `--example plugin_rule`. Skip loudly when it is absent so
    // a bare `cargo test` without that build does not report false coverage.
    let worker = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/plugin_rule");
    if !worker.exists() {
        eprintln!("skipping rust conformance: build with `--example plugin_rule` first");
        return;
    }
    let outcome = run_suite("rust-phrases.cases.json").await;
    assert!(outcome.passed(), "{:?}", outcome.cases);
}

#[tokio::test]
async fn javascript_and_typescript_suites_pass_every_case() {
    // The JS worker runs under `node`; skip loudly when node is not installed.
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipping JavaScript and TypeScript conformance: node is not on PATH");
        return;
    }
    for suite in ["js-phrases.cases.json", "typescript-owner.cases.json"] {
        let outcome = run_suite(suite).await;
        assert!(outcome.passed(), "{suite}: {:?}", outcome.cases);
    }
}

#[tokio::test]
async fn wrong_substring_fails_its_case_and_leaves_negatives_passing() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [
            { "rule": "phrases/avoid", "name": "wrong substring", "fixture": examples().join("sample.md"),
              "expect": [{ "finding": "phrases/avoid", "substring": "Zebra" }] },
            { "rule": "phrases/avoid", "name": "silent", "fixture": examples().join("clean.md"), "expect": [] }
        ]
    }));
    let outcome = Suite::load(&suite.path)
        .unwrap()
        .run(common::registry(), None, &Cancellation::default())
        .await
        .unwrap();
    assert!(!outcome.passed());
    assert!(outcome.cases[0].failure.is_some());
    assert!(outcome.cases[1].failure.is_none());
}

#[tokio::test]
async fn a_suite_rule_must_move_into_each_case() {
    let rule = "phrases/avoid";
    let config = json!(examples().join("policy.json"));
    let mut cases = json!([
        {"name": "hit", "text": "Café & tea", "format": "md",
         "expect": [{"finding": rule, "substring": "Café"}]},
        {"name": "quiet", "text": "tea", "format": "md", "expect": []}
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("suite.json");
    for fields in [
        format!(r#""rule":"{rule}","cases":{cases}"#),
        format!(r#""cases":{cases},"rule":"{rule}""#),
    ] {
        fs::write(&path, format!(r#"{{"config":{config},{fields}}}"#)).unwrap();
        let error = Suite::load(&path).unwrap_err();
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(error.contains("line 1 column"), "{error}");
        assert!(
            error.contains("Move the root-level `rule` into each case"),
            "{error}"
        );
        assert!(error.contains("keep `config` at the root"), "{error}");
    }

    for case in cases.as_array_mut().unwrap() {
        case["rule"] = json!(rule);
    }
    let mut migrated = json!({"config": config, "cases": cases});
    fs::write(&path, migrated.to_string()).unwrap();
    let outcome = Suite::load(&path)
        .unwrap()
        .run(common::registry(), None, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(outcome.cases.len(), 2);
    assert!(outcome.passed(), "{:?}", outcome.cases);

    migrated["rules"] = json!([rule]);
    fs::write(&path, migrated.to_string()).unwrap();
    let error = Suite::load(&path).unwrap_err();
    assert!(error.contains("unknown field `rules`"), "{error}");
    assert!(!error.contains("root-level"), "{error}");
}

#[test]
fn load_reports_unknown_expectation_fields_at_their_source() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [
            { "rule": "phrases/avoid", "name": "hit", "text": "Café", "format": "md",
              "expect": [{ "finding": "phrases/avoid", "substring": "Café", "wording": "wrong" }] },
            { "rule": "phrases/avoid", "name": "quiet", "text": "tea", "format": "md", "expect": [] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains(&suite.path.display().to_string()), "{error}");
    assert!(error.contains("unknown field `wording`"), "{error}");
    assert!(!error.contains("root-level"), "{error}");
    assert!(error.contains("line 1 column"), "{error}");
}

#[test]
fn invalid_assertions_cannot_silently_turn_into_wildcards() {
    for (key, value) in [
        ("code", json!(null)),
        ("message", json!(null)),
        ("code", json!("")),
        ("code", json!("a/b")),
    ] {
        let suite = Scratch::new(&json!({
            "config": examples().join("policy.json"),
            "cases": [
                {"rule":"phrases/avoid","name":"hit","text":"Café","format":"md",
                 "expect":[{"finding":"phrases/avoid","substring":"Café",(key):value}]},
                {"rule":"phrases/avoid","name":"quiet","text":"tea","format":"md"}
            ]
        }));
        assert!(Suite::load(&suite.path).is_err(), "{key} = {value}");
    }
}

#[test]
fn load_rejects_a_suite_with_no_negative_case() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [
            { "rule": "phrases/avoid", "name": "only positive", "fixture": examples().join("sample.md"),
              "expect": [{ "finding": "phrases/avoid", "substring": "Café" }] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("negative"), "{error}");
}

#[test]
fn load_rejects_a_case_that_sets_both_fixture_and_text() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [
            { "rule": "phrases/avoid", "name": "ambiguous", "fixture": examples().join("sample.md"),
              "text": "x", "format": "md", "expect": [] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("both fixture and text"), "{error}");
}

#[test]
fn load_rejects_a_format_beside_a_fixture_without_a_path() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [{"rule": "phrases/avoid", "name": "named", "fixture": examples().join("clean.md"), "format": "md",
                   "expect": []}]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("sets format"), "{error}");
}

#[test]
fn load_rejects_an_inline_format_that_is_not_a_bare_suffix() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [
            { "rule": "phrases/avoid", "name": "traversal", "text": "x", "format": "../escape", "expect": [] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("invalid format"), "{error}");
}

/// A rule that compares a skill's name with its directory, and with the names that
/// a neighboring file reserves. Only an override turns it on.
const SKILL_NAME: &str = r#"
import pathlib, re, sys
sys.path.insert(0, SDK)
from omnicaliber_worker import DocumentRule, Edit, Fix, Worker

def name(document, _options):
    directory = pathlib.PurePosixPath(document.path).parent.name
    found = re.search(r"^name: (.+)$", document.source, re.M)
    reserved = (pathlib.Path(document.root) / "reserved.txt").read_text().split()
    if found[1] == "duplicate":
        yield document.file_finding("Duplicate handle", code="duplicate-handle")
    elif found[1] == "both":
        yield document.source_finding(*found.span(1), "reserved name", code="reserved")
        yield document.source_finding(*found.span(1), directory, code="mismatch")
    elif found[1] != directory or found[1] in reserved:
        fix = Fix("safe", (Edit(*found.span(1), directory),))
        yield document.source_finding(*found.span(1), "wrong name", fix)

Worker("skills", "1.0.0", {"name": DocumentRule(name)}).serve()
"#;

/// A project whose suite is in a directory of its own.
struct Skills(tempfile::TempDir);

impl Skills {
    fn new() -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
        project.write(
            "worker.py",
            &SKILL_NAME.replace("SDK", &format!("{:?}", sdk.to_str().unwrap())),
        );
        let manifest = json!({
            "protocol": 2, "id": "skills", "version": "1.0.0",
            "command": ["python3", "./worker.py"],
            "rules": {"name": {
                "requires": ["source"],
                "options_schema": {"type": "object", "additionalProperties": false},
            }},
        });
        project.write("plugin.json", &manifest.to_string());
        let config = json!({
            "plugins": [{"manifest": "plugin.json", "version": "1.0.0"}],
            "rules": {"skills/name": {"enabled": false}},
            "overrides": [
                {"files": ["skills/**"], "rules": {"skills/name": {"enabled": true}}},
                {"files": ["skills/draft/**"], "rules": {"skills/name": {"enabled": false}}},
            ],
        });
        project.write("omnicaliber.json", &config.to_string());
        project.write("reserved.txt", "admin");
        project.write("tests/broken.md", "name: b\n");
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Why each case failed, if it did.
    async fn run(&self, cases: serde_json::Value) -> Vec<Option<String>> {
        let suite = json!({
            "config": "../omnicaliber.json", "cases": cases,
        });
        self.write("tests/suite.cases.json", &suite.to_string());
        Suite::load(&self.0.path().join("tests/suite.cases.json"))
            .unwrap()
            .run(common::registry(), None, &Cancellation::default())
            .await
            .unwrap()
            .cases
            .into_iter()
            .map(|case| case.failure)
            .collect()
    }
}

#[tokio::test]
async fn whole_file_assertions_distinguish_validation_errors() {
    let project = Skills::new();
    let case = |code: &str| {
        json!({
            "name":code, "rule":"skills/name", "path":"skills/a/SKILL.md", "text":"name: duplicate\n",
            "expect":[{"finding":"skills/name","whole_file":true,"code":code,"message":"Duplicate handle"}]
        })
    };
    let failures = project
        .run(json!([
            {"rule":"skills/name","name":"quiet","path":"skills/a/SKILL.md","text":"name: a\n"},
            case("duplicate-handle"), case("invalid-name")
        ]))
        .await;
    assert_eq!(&failures[..2], &[None, None]);
    assert!(failures[2].as_deref().unwrap().contains("duplicate-handle"));
}

#[tokio::test]
async fn expectations_distinguish_warnings_on_the_same_name() {
    let project = Skills::new();
    let case = |name: &str, directory: &str, text: &str, expect: serde_json::Value| {
        json!({
            "rule": "skills/name", "name": name, "path": format!("skills/{directory}/SKILL.md"),
            "text": format!("name: {text}\n"), "expect": expect
        })
    };
    let broad = json!({"finding":"skills/name","substring":"both"});
    let mismatch = json!({"finding":"skills/name","substring":"both","code":"mismatch"});
    let reserved = json!({"finding":"skills/name","substring":"both","code":"reserved"});
    let by_text = json!({"finding":"skills/name","substring":"bad","message":"wrong name"});
    let failures = project.run(json!([
        case("quiet", "a", "a", json!([])),
        case("two codes", "a", "both", json!([reserved, mismatch])),
        case("changed wording", "b", "both", json!([reserved, mismatch])),
        case("broad first", "a", "both", json!([broad, mismatch])),
        case("wrong code", "a", "both", json!([reserved, reserved])),
        case("text only", "a", "bad", json!([by_text])),
        case("missing code", "a", "bad", json!([{"finding":"skills/name","substring":"bad","code":"reserved"}])),
        case("partial text", "a", "bad", json!([{"finding":"skills/name","substring":"bad","message":"wrong"}])),
        case("different findings", "a", "both", json!([broad, {"finding":"skills/name","substring":"both","message":"reserved name","code":"mismatch"}])),
        case("too many copies", "a", "both", json!([broad, broad, broad]))
    ])).await;
    assert_eq!(&failures[..4], &[None, None, None, None]);
    assert_eq!(failures[5], None);
    for (index, detail) in [
        (4, "mismatch"),
        (6, "reserved"),
        (7, "wrong name"),
        (8, "reserved name"),
        (9, "missing"),
    ] {
        let failure = failures[index].as_deref().unwrap();
        assert!(failure.contains(detail), "{failure}");
    }
}

#[tokio::test]
async fn a_case_path_selects_overrides_and_reaches_the_rule() {
    let project = Skills::new();
    project.write("skills/a/SKILL.md", "name: on-disk\n");
    let wrong = |name: &str| json!([{"finding": "skills/name", "substring": name}]);
    let failures = project
        .run(json!([
            {"rule": "skills/name", "name": "in memory", "path": "skills/a/SKILL.md", "text": "name: a\n", "expect": []},
            {"rule": "skills/name", "name": "no such file", "path": "./skills/b/SKILL.md", "text": "name: a\n",
             "expect": wrong("a")},
            {"rule": "skills/name", "name": "reads a neighbor", "path": "skills/admin/SKILL.md", "text": "name: admin\n",
             "expect": wrong("admin")},
            {"rule": "skills/name", "name": "fixture", "path": "skills/a/SKILL.md", "fixture": "broken.md",
             "expect": wrong("b")},
            {"rule": "skills/name", "name": "named format", "path": "skills/a/SKILL.rst", "format": "md", "text": "name: a\n",
             "expect": []},
            {"rule": "skills/name", "name": "fixture in a named format", "path": "skills/b/SKILL.rst", "format": "md",
             "fixture": "broken.md", "expect": []},
        ]))
        .await;
    assert_eq!(failures, vec![None; 6]);
    let kept = fs::read_to_string(project.0.path().join("skills/a/SKILL.md")).unwrap();
    assert_eq!(kept, "name: on-disk\n");
    assert!(!project.0.path().join("skills/b").exists());
}

#[tokio::test]
async fn a_case_fails_when_its_path_leaves_the_rule_off() {
    let failures = Skills::new()
        .run(json!([
            {"rule": "skills/name", "name": "override", "path": "skills/draft/SKILL.md", "text": "name: x\n", "expect": []},
            {"rule": "skills/name", "name": "base", "path": "docs/a.md", "text": "name: x\n", "expect": []},
            {"rule": "skills/name", "name": "no path", "format": "md", "text": "name: x\n", "expect": []},
            {"rule": "skills/name", "name": "no extension", "path": "skills/a/SKILL", "text": "name: a\n", "expect": []},
        ]))
        .await;
    for (failure, reason) in
        failures
            .iter()
            .zip(["disabled", "disabled", "disabled", "no file extension"])
    {
        let failure = failure.as_ref().unwrap();
        assert!(failure.contains(reason), "{failure}");
    }
}

#[tokio::test]
async fn a_case_fails_when_its_path_gives_a_type_that_the_rule_skips() {
    let project = Skills::new();
    let config = json!({
        "plugins": [{"manifest": "plugin.json", "version": "1.0.0"}],
        "facets": {"doc": {"signals": [
            {"type": "doc/skill@1", "paths": ["skills/**"]},
            {"type": "doc/guide@1", "paths": ["guides/**"]},
        ]}},
        "rules": {"skills/name": {"requires": "doc/skill@1"}},
    });
    project.write("omnicaliber.json", &config.to_string());
    let failures = project
        .run(json!([
            {"rule": "skills/name", "name": "skill", "path": "skills/a/SKILL.md", "text": "name: a\n", "expect": []},
            {"rule": "skills/name", "name": "guide", "path": "guides/a/SKILL.md", "text": "name: a\n", "expect": []},
        ]))
        .await;
    assert_eq!(failures[0], None);
    let failure = failures[1].as_ref().unwrap();
    assert!(failure.contains("skills/name didn't run"), "{failure}");
}

#[tokio::test]
async fn a_fixed_case_uses_its_path_for_every_pass() {
    let project = Skills::new();
    let failures = project
        .run(json!([
            {"rule": "skills/name", "name": "fixed", "path": "skills/b/SKILL.md", "text": "name: a\n",
             "expect": [{"finding": "skills/name", "substring": "a"}], "fixed": "name: b\n"},
            {"rule": "skills/name", "name": "silent", "path": "skills/b/SKILL.md", "text": "name: b\n", "expect": []},
        ]))
        .await;
    assert_eq!(failures, vec![None; 2]);
    assert!(!project.0.path().join("skills").exists());
}

#[test]
fn load_rejects_a_path_that_names_no_file_in_the_project() {
    for path in [
        "/etc/a.md",
        "../a.md",
        "skills/../a.md",
        "skills/a.md/",
        "",
        ".",
        "skills/..",
    ] {
        let suite = Scratch::new(&json!({
            "config": examples().join("policy.json"),
            "cases": [{"rule": "phrases/avoid", "name": "outside", "text": "x", "path": path, "expect": []}]
        }));
        let error = Suite::load(&suite.path).unwrap_err();
        assert!(error.contains("invalid path"), "{path}: {error}");
    }
}

#[test]
fn load_rejects_inline_text_with_neither_a_path_nor_a_format() {
    let suite = Scratch::new(&json!({
        "config": examples().join("policy.json"),
        "cases": [{"rule": "phrases/avoid", "name": "untyped", "text": "x", "expect": []}]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("requires a path or a format"), "{error}");
}

/// A scratch case file in a process-unique temp dir, removed on drop. Fixtures
/// are referenced by absolute path, so nothing is copied beside it.
struct Scratch {
    path: PathBuf,
    dir: PathBuf,
}
impl Scratch {
    fn new(suite: &serde_json::Value) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "lint-harness-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("suite.cases.json");
        fs::write(&path, serde_json::to_string(suite).unwrap()).unwrap();
        Self { path, dir }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A case can test a rule that reads other files, as the command line runs it.
#[tokio::test]
async fn a_case_reads_the_projects_that_the_configuration_names() {
    let directory = tempfile::tempdir().unwrap();
    let write = |path: &str, text: String| {
        fs::write(directory.path().join(path), text).unwrap();
    };
    fs::create_dir(directory.path().join("docs")).unwrap();
    write("docs/guide.md", "# Setup\n".into());
    let projects =
        json!({"projects": [{"name": "docs", "root": "docs", "revision": "test"}]}).to_string();
    write("references.json", projects);
    let rule = "omnicaliber/references-exist";
    write(
        "omnicaliber.json",
        json!({"project": "references.json", "rules": {rule: {}}}).to_string(),
    );
    let missing = "See [the guide](missing.md).\n";
    let suite = json!({"config": "omnicaliber.json", "cases": [
        {"rule": rule, "name": "present", "path": "docs/new.md", "text": "See [the guide](guide.md).\n",
         "expect": []},
        {"rule": rule, "name": "missing", "path": "docs/new.md", "text": missing,
         "expect": [{"finding": rule, "substring": "missing.md"}]},
    ]});
    write("suite.json", suite.to_string());
    let outcome = Suite::load(&directory.path().join("suite.json"))
        .unwrap()
        .run(common::registry(), None, &Cancellation::default())
        .await
        .unwrap();
    assert!(outcome.passed(), "{:?}", outcome.cases);
}

#[test]
fn silence_is_required_for_each_rule() {
    let suite = Scratch::new(&json!({
        "config": "policy.json",
        "cases": [
            {"rule": "a/first", "name": "quiet", "text": "", "format": "md", "expect": []},
            {"rule": "a/second", "name": "loud", "text": "x", "format": "md",
             "expect": [{"finding": "a/second", "substring": "x"}]}
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(
        error.contains("a/second") && error.contains("silent"),
        "{error}"
    );
}

#[test]
fn inline_files_need_distinct_paths_and_unambiguous_expectations() {
    let file = json!({"path": "a.md", "text": "x"});
    for mut case in [
        json!({"files": []}),
        json!({"files": [file], "fixture": "b.md"}),
        json!({"files": [file], "fixed": ""}),
        json!({"files": [file, {"path": "./a.md", "text": ""}]}),
        json!({"files": [{"path": "../a.md", "text": ""}]}),
        json!({"files": [file], "expect": [{"finding": "a/b", "substring": "x"}]}),
        json!({"files": [file], "expect": [{"finding": "a/b", "path": "b.md", "substring": "x"}]}),
    ] {
        case["name"] = json!("invalid");
        case["rule"] = json!("a/b");
        let suite = Scratch::new(&json!({"config": "policy.json", "cases": [
            {"rule": "a/b", "name": "silent", "files": [file], "expect": []}, case
        ]}));
        let error = Suite::load(&suite.path).unwrap_err();
        assert!(error.contains(r#"case "invalid""#), "{case}: {error}");
        if case.get("expect").is_some() {
            assert!(error.contains("rule a/b, cases[1].expect[0]"), "{error}");
        }
    }
}

#[test]
fn unnamed_case_errors_identify_the_expectation_by_index() {
    let suite = Scratch::new(&json!({"config": "policy.json", "cases": [
        {"rule": "a/b", "name": "quiet", "text": "", "format": "md"},
        {"rule": "a/b", "text": "x", "format": "md",
         "expect": [{"finding": "a/b", "whole_file": false}]}
    ]}));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("rule a/b, cases[1].expect[0]"), "{error}");
}

#[test]
fn expectations_require_one_explicit_location() {
    let choice = "nonempty `substring` or `whole_file: true`";
    for (want, reason) in [
        (json!({"finding": "a/b"}), choice),
        (json!({"finding": "a/b", "substring": ""}), choice),
        (json!({"finding": "a/b", "whole_file": false}), choice),
        (
            json!({"finding": "a/b", "substring": "owner", "whole_file": true}),
            choice,
        ),
        (
            json!({"finding": "a/b", "substring": "owner", "whole_file": false}),
            choice,
        ),
        (
            json!({"finding": "a/b", "substring": null, "whole_file": true}),
            "null",
        ),
        (
            json!({"finding": "a/b", "substring": "owner", "whole_file": null}),
            "null",
        ),
        (
            json!({"finding": "a/other", "whole_file": true}),
            "another rule",
        ),
    ] {
        let suite = Scratch::new(&json!({"config": "policy.json", "cases": [
            {"rule": "a/b", "name": "quiet", "text": "", "format": "md"},
            {"rule": "a/b", "name": "invalid", "text": "x", "format": "md",
             "expect": [want]}
        ]}));
        let error = Suite::load(&suite.path).unwrap_err();
        assert!(error.contains(reason), "{want}: {error}");
        assert!(
            error.contains(r#"case "invalid", rule a/b, cases[1].expect[0]"#),
            "{error}"
        );
    }
}

#[tokio::test]
async fn whole_file_rejects_a_key_span() {
    let suite = Scratch::new(&json!({
        "config": examples().join("python-owner-policy.json"),
        "cases": [
            {"rule": "python-owner/check", "name": "quiet", "text": "team: Platform", "format": "yaml"},
            {"rule": "python-owner/check", "name": "key", "text": "owner: Platform", "format": "yaml",
             "expect": [{"finding": "python-owner/check", "whole_file": true}]}
        ]
    }));
    let result = Suite::load(&suite.path)
        .unwrap()
        .run(common::registry(), None, &Cancellation::default())
        .await
        .unwrap();
    let error = result.cases[1].failure.as_ref().unwrap();
    assert!(
        error.contains("(whole file)")
            && error.contains("unexpected")
            && error.contains("~ \"owner\""),
        "{error}"
    );
}
