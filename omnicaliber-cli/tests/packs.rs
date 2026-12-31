//! Check the policy through the public CLI in a fresh directory.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::Value;
use std::{fs, path::Path, time::Duration};

async fn run(root: &Path, args: &[&str], code: i32) -> String {
    invoke(root, args, code).await.0
}

async fn invoke(root: &Path, args: &[&str], code: i32) -> (String, String) {
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root)
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {} {text}",
        String::from_utf8_lossy(&output.stderr)
    );
    (text, String::from_utf8(output.stderr).unwrap())
}

const INIT: &[&str] = &["pack", "init", "adr@1"];
const TRY: &[&str] = &["pack", "try", "adr@1"];
const INSPECT: &[&str] = &["pack", "inspect", "adr@1"];
const CHECK: &[&str] = &[
    "check",
    "--output-format",
    "json",
    "**/*.md",
    "docs/decisions/[0-9][0-9][0-9][0-9]-*.md",
];
const HEADINGS: &str = "## Context\n## Decision\n## Consequences\n";

#[tokio::test]
async fn help_groups_options_by_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let help = run(root, &["--help"], 0).await;
    assert!(
        help.contains("local JSON") && help.contains("GitHub"),
        "{help}"
    );
    let pack = run(root, &["pack", "--help"], 0).await;
    assert!(pack.contains("Bundled adr@1 has no digest"), "{pack}");
    assert!(
        pack.contains("For local JSON and GitHub only, pass the reviewed source.sha256"),
        "{pack}"
    );
    for action in ["inspect", "try", "init"] {
        let help = run(root, &["pack", action, "--help"], 0).await;
        for label in [
            "Bundled adr@1 only",
            "GitHub only",
            "Local JSON and GitHub only",
            "Optional for inspect and try, required for init",
            "plugin add",
        ] {
            assert!(help.contains(label), "{help}");
        }
        for source in ["adr@1", "./team.json", r#""$REPO" --tag"#] {
            assert!(help.contains(&format!("pack {action} {source}")), "{help}");
        }
    }
}

#[tokio::test]
async fn mismatched_options_fail_before_accessing_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = "https://github.com/team/guide";
    for action in ["inspect", "try", "init"] {
        for (source, flag, message) in [
            ("adr@1", "--approve", "local JSON file or GitHub URL"),
            ("adr@1", "--tag", "--tag requires a GitHub URL"),
            ("team.json", "--tag", "--tag requires a GitHub URL"),
            ("team.json", "--records", "only to bundled adr@1"),
            ("team.json", "--section", "only to bundled adr@1"),
            (repo, "--records", "only to bundled adr@1"),
            (repo, "--section", "only to bundled adr@1"),
        ] {
            let args = ["pack", action, source, flag, "value"];
            let (_, error) = invoke(root, &args, 2).await;
            assert!(error.contains(message), "{args:?} {error}");
        }
    }
    for source in ["team.json", repo] {
        let (_, error) = invoke(root, &["pack", "try", source, "--summary"], 2).await;
        assert!(error.contains("only to bundled adr@1"), "{error}");
        let (_, error) = invoke(root, &["pack", "init", source], 2).await;
        assert!(
            error.contains("--approve") && error.contains("source.sha256"),
            "{error}"
        );
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[tokio::test]
async fn preview_agrees_with_saved_policy_and_preserves_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(run(root, &["pack", "list"], 0).await.contains("adr@1"));
    let guide = root.join("README.md");
    fs::write(&guide, "[ADR 0001](docs/decisions/0002-next.md)").unwrap();
    assert!(run(root, INSPECT, 2).await.contains("input_error"));
    let alternate = root.join("docs/adr");
    fs::create_dir_all(&alternate).unwrap();
    fs::write(alternate.join("0001-old.md"), HEADINGS).unwrap();
    fs::write(&guide, "[ADR 0001](docs/adr/0001-old.md)").unwrap();
    let (output, error) = invoke(root, TRY, 2).await;
    let (_, text) = invoke(root, &[TRY, &["--text"]].concat(), 2).await;
    assert!(
        text.contains("--records") && text.contains("docs/decisions"),
        "{text}"
    );
    assert!(output.is_empty(), "{output}");
    assert!(
        error.contains("--records") && error.contains("docs/decisions"),
        "{error}"
    );
    run(root, &[TRY, &["--records", "docs/adr"]].concat(), 0).await;
    fs::remove_dir_all(alternate).unwrap();
    fs::write(&guide, "[ADR 0001](docs/decisions/0002-next.md)").unwrap();
    run(root, INIT, 2).await;
    let records = root.join("docs/decisions");
    fs::create_dir_all(&records).unwrap();
    let old = records.join("0001-old.md");
    fs::write(&old, "---\nsuperseded_by: '9999'\n---\n## Context\n").unwrap();
    fs::write(records.join("0002-next.md"), HEADINGS).unwrap();
    let inspect: Value = serde_json::from_str(&run(root, INSPECT, 0).await).unwrap();
    let preview = run(root, TRY, 1).await;
    let report: Value = serde_json::from_str(&preview).unwrap();
    let findings = report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["findings"].as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(findings.len(), 4, "{preview}");
    for rule in [
        "omnicaliber/link-text-matches-destination",
        "omnicaliber/valid-adr-replacement",
        "omnicaliber/required-sections",
    ] {
        assert!(findings.iter().any(|f| f["rule_id"] == rule), "{preview}");
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    run(root, INIT, 0).await;
    for (name, key) in [
        ("omnicaliber.json", "config"),
        ("omnicaliber-project.json", "project"),
    ] {
        let saved: Value = serde_json::from_slice(&fs::read(root.join(name)).unwrap()).unwrap();
        assert_eq!(inspect[key], saved);
    }
    let saved: Value = serde_json::from_str(&run(root, CHECK, 1).await).unwrap();
    assert_eq!(
        report["artifacts"].as_array().unwrap().len(),
        saved["artifacts"].as_array().unwrap().len()
    );
    for (a, b) in report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .zip(saved["artifacts"].as_array().unwrap())
    {
        assert_eq!(a["path"], b["path"]);
        assert_eq!(a["findings"], b["findings"]);
    }
    fs::write(old, format!("---\nsuperseded_by: '0002'\n---\n{HEADINGS}")).unwrap();
    fs::write(guide, "[ADR 0002](docs/decisions/0002-next.md) — ADR 0001").unwrap();
    run(root, CHECK, 0).await;
    run(root, TRY, 0).await;
    let config = root.join("omnicaliber.json");
    fs::write(&config, "edited").unwrap();
    run(root, INIT, 2).await;
    assert_eq!(fs::read_to_string(config).unwrap(), "edited");
    run(root, TRY, 0).await;
}

#[tokio::test]
async fn mapped_records_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("records")).unwrap();
    fs::write(root.join("records/0123-a.md"), "## Outcome").unwrap();
    let options = ["--records", "records", "--section", "Outcome"];
    run(root, &[INSPECT, &options].concat(), 0).await;
    run(root, &[TRY, &options].concat(), 0).await;
    let config = root.join("omnicaliber.json5");
    fs::write(&config, "// local").unwrap();
    run(root, &[INIT, &options].concat(), 2).await;
    let inventory = root.join("omnicaliber-project.json");
    assert!(!inventory.exists());
    fs::remove_file(config).unwrap();
    let lock = root.join("omnicaliber.plugins.lock");
    fs::write(&lock, "untrusted").unwrap();
    run(root, &[TRY, &options].concat(), 0).await;
    run(root, &[INIT, &options].concat(), 2).await;
    assert!(!inventory.exists());
    fs::remove_file(lock).unwrap();
    fs::write(&inventory, "custom").unwrap();
    run(root, &[INIT, &options].concat(), 2).await;
    assert_eq!(fs::read_to_string(&inventory).unwrap(), "custom");
    assert!(!root.join("omnicaliber.json").exists());
    fs::remove_file(inventory).unwrap();
    run(root, &[INIT, &options].concat(), 0).await;
}

#[cfg(unix)]
#[tokio::test]
async fn preview_explains_skipped_links_when_no_record_is_available() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let records = root.join("docs/decisions");
    fs::create_dir_all(&records).unwrap();
    fs::write(root.join("README.md"), HEADINGS).unwrap();
    std::os::unix::fs::symlink("../../README.md", records.join("0001-linked.md")).unwrap();
    let (output, error) = invoke(root, TRY, 2).await;
    let (_, text) = invoke(root, &[TRY, &["--text"]].concat(), 2).await;
    assert!(text.contains("0001-linked.md"), "{text}");
    assert!(output.is_empty(), "{output}");
    for expected in [
        "0001-linked.md",
        "discovery does not follow symlinks",
        "no lintable files matched pattern",
        "--records",
    ] {
        assert!(error.contains(expected), "{error}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reject_paths_outside_the_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::os::unix::fs::symlink("..", root.join("outside")).unwrap();
    for path in ["../records", "outside/records", "a/*"] {
        run(root, &[TRY, &["--records", path]].concat(), 2).await;
    }
}

#[tokio::test]
async fn local_pack_uses_the_reviewed_bytes_and_only_the_declared_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/example.md"), "Inside — checked").unwrap();
    fs::write(root.join("outside.md"), "Outside — skipped").unwrap();
    let file = root.join("team.json");
    let bytes=serde_json::to_vec(&serde_json::json!([{
        "id":"team@1","author":"Team","description":"Check docs","source":"team.json",
        "engine":env!("CARGO_PKG_VERSION"),"rules":{},
        "overrides":[{"files":["docs/**"],"rules":{"omnicaliber/no-em-dash":{"enabled":true,"severity":"error"}}}]
    }])).unwrap();
    fs::write(&file, &bytes).unwrap();
    let inspect: Value =
        serde_json::from_str(&run(root, &["pack", "inspect", "team.json"], 0).await).unwrap();
    let pin = inspect["source"]["sha256"].as_str().unwrap();
    run(root, &["pack", "init", "team.json"], 2).await;
    let init = ["pack", "init", "team.json", "--approve", pin];
    fs::write(&file, [&bytes[..], b" "].concat()).unwrap();
    for action in ["inspect", "try", "init"] {
        let (_, error) = invoke(root, &["pack", action, "team.json", "--approve", pin], 2).await;
        assert!(error.contains("pack digest differs"), "{error}");
    }
    assert!(!root.join("omnicaliber.json").exists());
    fs::write(&file, bytes).unwrap();
    run(root, &["pack", "inspect", "team.json", "--approve", pin], 0).await;
    run(root, &["pack", "try", "team.json"], 1).await;
    run(root, &["pack", "try", "team.json", "--approve", pin], 1).await;
    run(root, &init, 0).await;
    assert!(!root.join("omnicaliber-project.json").exists());
    fs::remove_file(file).unwrap();
    fs::write(root.join("docs/example.md"), "Repaired").unwrap();
    run(root, &["check", "**/*.md"], 0).await;
}

#[tokio::test]
async fn summary_pairs_decisions_with_selected_sections() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("-decisions")).unwrap();
    let long = "é".repeat(110);
    fs::write(
        root.join("-decisions/0001-store.md"),
        format!("# Store\n\n## Decision Outcome\n\n{long}\n## Other\nprivate"),
    )
    .unwrap();
    fs::write(
        root.join("-decisions/0002-wait.md"),
        "> ## Decision Outcome\n",
    )
    .unwrap();
    fs::write(root.join("guide.md"), "private").unwrap();
    let args = [
        TRY,
        &[
            "--records=-decisions",
            "--section",
            "  Decision   Outcome ",
            "--section=-Appendix",
            "--summary",
        ],
    ]
    .concat();
    let mut text = args.clone();
    text.pop();
    text.push("--text");
    let (out, err) = invoke(root, &text, 1).await;
    assert!(out.contains("0002-wait.md"), "{out}");
    assert!(
        err.contains("omnicaliber/required-sections") && err.contains("pack inspect"),
        "{err}"
    );
    let output = run(root, &args, 1).await;
    assert!(!output.contains("private"));
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["complete"], true);
    let records = report["records"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    let first = &records[0]["sections"][0];
    assert_eq!(first["line"], 3);
    assert_eq!(first["truncated"], true);
    assert_eq!(first["excerpt"], "é".repeat(100));
    assert_eq!(records[1]["sections"][0]["missing"], true);
    let detail = report["full_excerpts_argv"].as_array().unwrap();
    let args_full: Vec<_> = detail
        .iter()
        .skip(1)
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let full = run(root, &args_full, 1).await;
    assert!(full.contains(&long));
    assert!(!full.contains("private"));
    fs::write(root.join("-decisions/0003-bad.md"), [0xff]).unwrap();
    let partial: Value = serde_json::from_str(&run(root, &args, 2).await).unwrap();
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["records"][0]["sections"][0], *first);
    assert_eq!(partial["records"][2]["complete"], false);
}
