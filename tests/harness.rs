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
async fn javascript_suite_passes_every_case() {
    // The JS worker runs under `node`; skip loudly when node is not installed.
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipping javascript conformance: node is not on PATH");
        return;
    }
    let outcome = run_suite("js-phrases.cases.json").await;
    assert!(outcome.passed(), "{:?}", outcome.cases);
}

#[tokio::test]
async fn wrong_substring_fails_its_case_and_leaves_negatives_passing() {
    let suite = Scratch::new(&json!({
        "policy": examples().join("policy.json"),
        "rule": "phrases/avoid",
        "cases": [
            { "name": "wrong substring", "fixture": examples().join("sample.md"),
              "expect": [{ "finding": "phrases/avoid", "substring": "Zebra" }] },
            { "name": "silent", "fixture": examples().join("clean.md"), "expect": [] }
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

#[test]
fn load_rejects_a_suite_with_no_negative_case() {
    let suite = Scratch::new(&json!({
        "policy": examples().join("policy.json"),
        "rule": "phrases/avoid",
        "cases": [
            { "name": "only positive", "fixture": examples().join("sample.md"),
              "expect": [{ "finding": "phrases/avoid", "substring": "Café" }] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("negative"), "{error}");
}

#[test]
fn load_rejects_a_case_that_sets_both_fixture_and_text() {
    let suite = Scratch::new(&json!({
        "policy": examples().join("policy.json"),
        "rule": "phrases/avoid",
        "cases": [
            { "name": "ambiguous", "fixture": examples().join("sample.md"),
              "text": "x", "format": "md", "expect": [] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("both fixture and text"), "{error}");
}

#[test]
fn load_rejects_an_inline_format_that_is_not_a_bare_suffix() {
    let suite = Scratch::new(&json!({
        "policy": examples().join("policy.json"),
        "rule": "phrases/avoid",
        "cases": [
            { "name": "traversal", "text": "x", "format": "../escape", "expect": [] }
        ]
    }));
    let error = Suite::load(&suite.path).unwrap_err();
    assert!(error.contains("invalid format"), "{error}");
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
