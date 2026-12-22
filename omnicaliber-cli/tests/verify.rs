//! Exercise approved-source review through the ordinary check command.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

const ID: &str = "omnicaliber/fact-check-with-approved-sources";

async fn check(dir: &Path, args: &[&str]) -> Output {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command
        .current_dir(dir)
        .env_remove("OPENROUTER_API_KEY")
        .args([
            "check",
            "--no-env-file",
            "--no-cache",
            "--config",
            "policy.json",
            "--output-format",
            "json",
        ])
        .args(args)
        .kill_on_drop(true);
    tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .unwrap_or_else(|_| panic!("check timed out for {args:?}"))
        .unwrap()
}

fn policy(dir: &Path, references: &[&str]) {
    fs::write(
        dir.join("policy.json"),
        json!({"rules":{"omnicaliber/no-em-dash":{}, ID:{"options":{
            "scope":"Enterprise", "references":references, "claim_contains":["PHONE"]
        }}}})
        .to_string(),
    )
    .unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("offer.md"),
        "We sell tea. Phone support runs all day.",
    )
    .unwrap();
    fs::write(dir.path().join("support.txt"), "Phone lines are open 24/7.").unwrap();
    fs::create_dir(dir.path().join("contracts")).unwrap();
    fs::write(
        dir.path().join("contracts/hours.md"),
        "# Hours\n\nWeekdays only.\n\n## Draft\n\nSaturday too.",
    )
    .unwrap();
    fs::write(
        dir.path().join("budget.json"),
        include_str!("../../examples/verification-budget.json"),
    )
    .unwrap();
    policy(dir.path(), &["support.txt", "contracts/*.md"]);
    dir
}

const PLAN: &[&str] = &[
    "--plan",
    "--budget",
    "budget.json",
    "--rule",
    ID,
    "offer.md",
];

#[tokio::test]
async fn check_plans_only_selected_sentences_without_credentials() {
    let dir = fixture();
    let preview = check(dir.path(), PLAN).await;
    assert!(preview.status.success(), "{:?}", preview.stderr);
    let output: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(output["planning"], true);
    assert_eq!(output["reported_usd"], 0.0);
    assert_eq!(output["entries"].as_array().unwrap().len(), 1);
    assert_eq!(output["entries"][0]["context"]["artifact"], "offer.md");
    fs::write(dir.path().join("offer.md"), "<!-- omnicaliber-disable-next-line omnicaliber/fact-check-with-approved-sources: accepted -->\nPhone support runs all day.\n\nWe sell tea.").unwrap();
    let hidden = check(dir.path(), PLAN).await;
    assert!(hidden.status.success(), "{:?}", hidden.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&hidden.stdout).unwrap()["entries"],
        json!([])
    );
    fs::write(dir.path().join("offer.md"), "<!-- omnicaliber-disable-next-line omnicaliber/fact-check-with-approved-sources: accepted -->\nWe sell tea.").unwrap();
    assert_eq!(check(dir.path(), PLAN).await.status.code(), Some(2));
}

#[tokio::test]
async fn missing_authority_and_self_references_cannot_pass() {
    let dir = fixture();
    fs::hard_link(dir.path().join("offer.md"), dir.path().join("alias.md")).unwrap();
    for (path, expected) in [
        ("alias.md", "self-reference"),
        ("lost.md", "lost.md"),
        ("contracts/*.txt", "no approved documents"),
        ("contracts/*/*.md", "checkout-relative"),
        ("../other.md", "checkout-relative"),
    ] {
        policy(dir.path(), &["support.txt", path]);
        let output = check(dir.path(), PLAN).await;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[tokio::test]
async fn requires_a_budget_only_when_selected() {
    let dir = fixture();
    let missing = check(dir.path(), &["offer.md"]).await;
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--budget"));
    assert!(
        check(
            dir.path(),
            &["--rule", "omnicaliber/no-em-dash", "offer.md"]
        )
        .await
        .status
        .success()
    );
}
