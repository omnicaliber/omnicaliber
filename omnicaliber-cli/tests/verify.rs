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
    assert!(output["reported_usd"].is_null());
    let stage = &output["conditional_stages"][2];
    assert_eq!(stage["model"], "openai/gpt-4.1-mini");
    assert_eq!(stage["max_tokens"], 2048);
    assert_eq!(stage["rates"]["output_per_million"], 1.6);
    assert!(stage["estimated_usd"].is_null());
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

#[tokio::test]
async fn missing_prices_leave_a_partial_plan() {
    for model in ["openai/gpt-4.1-mini", "typesafe/jev-1.14"] {
        let dir = fixture();
        let path = dir.path().join("budget.json");
        let mut budget: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        budget["models"].as_object_mut().unwrap().remove(model);
        fs::write(&path, budget.to_string()).unwrap();
        let preview = check(dir.path(), PLAN).await;
        assert_eq!(preview.status.code(), Some(2), "{preview:?}");
        let output: Value = serde_json::from_slice(&preview.stdout).unwrap();
        assert!(output["estimated_usd"].is_null());
        assert_eq!(output["summary"]["partial"], true);
        assert!(output["summary"]["headroom_usd"].is_null());
        if model.starts_with("openai") {
            assert_eq!(output["conditional_stages"][2]["problem"], "missing price");
            assert!(output["priced_estimated_usd"].as_f64().unwrap() > 0.0);
        } else {
            assert_eq!(output["missing_prices"], json!([model]));
        }
    }
}

#[tokio::test]
async fn planning_reports_the_selected_verifier_before_a_claim_can_pass_selection() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("policy.json"), json!({"rules":{"omnicaliber/fact-check":{"options":{"fact_check":{"verifier":"parallel"}}}}}).to_string()).unwrap();
    fs::write(
        root.join("offer.md"),
        include_str!("../../examples/approved-source/proposal.md"),
    )
    .unwrap();
    let mut prices: Value =
        serde_json::from_str(include_str!("../../examples/verification-budget.json")).unwrap();
    for priced in [false, true] {
        if priced {
            prices["models"]["parallel/base"] = prices["models"]["typesafe/jev-1.14"].clone();
            fs::write(root.join("budget.json"), prices.to_string()).unwrap();
        }
        let preview = check(root, &["--plan", "--budget", "budget.json", "offer.md"]).await;
        assert_eq!(
            preview.status.code(),
            Some(if priced { 0 } else { 2 }),
            "{preview:?}"
        );
        let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
        assert_eq!(plan["summary"]["partial"], !priced);
        assert_eq!(plan["summary"]["headroom_usd"].is_number(), priced);
        let stage = &plan["conditional_stages"][0];
        assert_eq!(stage["model"], "parallel/base");
        assert_eq!(stage["rates"].is_object(), priced);
        assert_eq!(stage["problem"].is_null(), priced);
        if !priced {
            assert_eq!(plan["missing_prices"], json!(["parallel/base"]));
        }
    }
}

#[tokio::test]
async fn rounds_keep_only_priced_subtotals_when_localization_is_unpriced() {
    let dir = fixture();
    let root = dir.path();
    policy(root, &["support.txt"]);
    fs::write(
        root.join("budget.json"),
        include_str!("../../examples/budget.json5"),
    )
    .unwrap();
    fs::write(
        root.join("suite.json"),
        json!({"config":"policy.json","cases":[{
            "name":"phone","check":["offer.md"],"files":[
                {"path":"offer.md","text":"Phone support runs all day."},
                {"path":"support.txt","text":"Phone lines are open 24/7."}],
            "rules":[ID],"expect":[{"rule":ID,"lines":[]}]
        }]})
        .to_string(),
    )
    .unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(root)
        .env_remove("OPENROUTER_API_KEY")
        .args([
            "test",
            "suite.json",
            "--plan",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "2",
        ])
        .kill_on_drop(true);
    let preview = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.status.code(), Some(2), "{preview:?}");
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(
        plan["conditional_stages"][2]["problem"], "missing price",
        "{preview:?}"
    );
    let rounds = plan["rounds"].as_array().unwrap();
    assert_eq!(rounds.len(), 2);
    for round in rounds {
        assert_eq!(round["partial"], true);
        assert_eq!(round["priced_requests"], 1);
        assert!(round["estimated_usd"].is_null());
        assert!(round["priced_estimated_usd"].as_f64().unwrap() > 0.0);
    }
}
