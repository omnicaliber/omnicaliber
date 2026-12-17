//! Compare actual reports, including paths outside a review's inline diff.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const CLI: &str = env!("CARGO_BIN_EXE_omnicaliber");

fn invoke(dir: &Path, command: &mut Command, status: i32) -> Vec<u8> {
    let output = dir.join("stdout");
    let mut child = command
        .current_dir(dir)
        .stdout(Stdio::from(fs::File::create(&output).unwrap()))
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if let Some(exit) = child.try_wait().unwrap() {
            assert_eq!(exit.code(), Some(status), "{command:?}");
            return fs::read(output).unwrap();
        }
        if start.elapsed() > Duration::from_secs(30) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("timed out: {command:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn compare(dir: &Path, status: i32) -> Value {
    serde_json::from_slice(&invoke(
        dir,
        Command::new(CLI).args(["run-diff", "old", "new", "--output-format", "json"]),
        status,
    ))
    .unwrap()
}

#[test]
fn absence_requires_completed_comparable_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let config = |severity: &str| {
        fs::write(
            dir.join("omnicaliber.json"),
            json!({"rules":{"omnicaliber/no-em-dash":{"severity":severity}}}).to_string(),
        )
        .unwrap();
    };
    config("error");
    let save = |name: &str, text: &str, status| {
        fs::write(dir.join("outside.md"), text).unwrap();
        let sarif = invoke(
            dir,
            Command::new(CLI).args(["--save-run", name, "--output-format", "sarif", "outside.md"]),
            status,
        );
        fs::write(dir.join("report.sarif"), sarif).unwrap();
    };
    let source = "Alpha — beta.\n";
    save("old", source, 1);
    let original = fs::read(dir.join("old")).unwrap();
    assert!(compare(dir, 2)["error"].is_string());
    save("new", "Fixed.\n", 0);
    assert_eq!(compare(dir, 0)["counts"]["resolved"], 1);
    save(
        "new",
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: example -->\nAlpha — beta.\n",
        0,
    );
    assert_eq!(compare(dir, 0)["counts"]["uncertain"], 1);
    save("new", &format!("Intro.\n\n{source}"), 1);
    assert_eq!(compare(dir, 0)["counts"]["unchanged"], 1);
    save("new", &source.repeat(2), 1);
    assert_eq!(compare(dir, 0)["counts"]["uncertain"], 1);
    config("warning");
    save("new", source, 0);
    let diff = compare(dir, 0);
    assert_eq!(diff["counts"]["changed"], 1);
    let path = std::env::join_paths(
        std::iter::once(Path::new(CLI).parent().unwrap().to_owned())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let summary = dir.join("summary");
    invoke(
        dir,
        Command::new("python3")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../github/report.py"))
            .args([
                "--base-run",
                "old",
                "--head-run",
                "new",
                "--report",
                "report.sarif",
                "--reporter",
                "github-annotations",
                "--lint-exit-code",
                "1",
            ])
            .env("PATH", path)
            .env("GITHUB_STEP_SUMMARY", &summary),
        1,
    );
    let text = fs::read_to_string(summary).unwrap();
    let comparison = text.split("## OmniCaliber\n").next().unwrap();
    for (state, total) in diff["counts"].as_object().unwrap() {
        assert!(
            comparison.contains(&format!("{total} {state}")),
            "{comparison}"
        );
    }
    assert!(comparison.contains("outside.md:1"));
    assert_eq!(fs::read(dir.join("old")).unwrap(), original);
}

#[test]
fn retain_valid_results_and_explain_lost_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    )
    .unwrap();
    fs::write(dir.join("a.md"), "Alpha — beta.").unwrap();
    fs::write(dir.join("clean.md"), "Fine.").unwrap();
    invoke(
        dir,
        Command::new(CLI).args(["--save-run", "old", "a.md", "clean.md"]),
        1,
    );
    let old: Value = serde_json::from_slice(&fs::read(dir.join("old")).unwrap()).unwrap();
    let check = |new: &Value, status| {
        fs::write(dir.join("new"), new.to_string()).unwrap();
        compare(dir, status)
    };
    let mut new = old.clone();
    new["artifacts"] = json!([]);
    let excluded = check(&new, 0);
    assert_eq!(excluded["counts"]["uncertain"], 1);
    assert!(
        excluded["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["path"] == "clean.md" && c["kind"] == "artifact_removed")
    );
    new = old.clone();
    let a = &mut new["artifacts"][0];
    a["findings"] = json!([]);
    a["completed"] = json!([]);
    a["selected"] = json!([]);
    a["skipped"] = json!([{"rule":"omnicaliber/no-em-dash","reason":"disabled"}]);
    let disabled = check(&new, 0);
    assert_eq!(disabled["counts"]["uncertain"], 1);
    assert!(disabled["coverage"].to_string().contains("rule_removed"));
    new = old.clone();
    new["artifacts"][0]["findings"] = json!([]);
    new["artifacts"][0]["inputs"] =
        json!({"omnicaliber/no-em-dash":{"source":{"error":"missing"}}});
    assert_eq!(check(&new, 0)["counts"]["resolved"], 0);
    new["artifacts"][0]["failures"] = json!([{"message":"extractor failed"}]);
    new["artifacts"][0]["completed"] = json!([]);
    new["artifacts"][1]["findings"] = old["artifacts"][0]["findings"].clone();
    new["completion"] = json!("partial");
    new["gate"] = json!("error");
    new["command"]["outcome"] = json!("failed");
    let partial = check(&new, 0);
    assert_eq!(partial["counts"]["new"], 1);
    assert_eq!(partial["counts"]["uncertain"], 1);
    assert!(partial["coverage"].to_string().contains("extractor failed"));
    new = old.clone();
    new["artifacts"][0]["findings"] = json!([]);
    new["gate"] = json!("clean");
    new["command"]["outcome"] = json!("failed");
    let failed = check(&new, 0);
    assert_eq!(failed["new"]["command"]["outcome"], "failed");
    assert_eq!(failed["new"]["gate"], "clean");
    new["tool_version"] = json!("other");
    assert_eq!(check(&new, 0)["counts"]["resolved"], 0);
    new["version"] = json!(999);
    assert!(check(&new, 2)["error"].is_string());
}

#[test]
fn a_suppression_in_a_combined_source_stage_prevents_resolution() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/max-lines":{"severity":"error","options":{"max":1}}}}"#,
    )
    .unwrap();
    for (name, comment, status) in [
        ("old", "# hello", 1),
        (
            "new",
            "# omnicaliber-disable-next-line omnicaliber/max-lines: example",
            0,
        ),
    ] {
        fs::write(dir.join("a.py"), format!("{comment}\nhello\n")).unwrap();
        invoke(
            dir,
            Command::new(CLI).args([
                "--save-run",
                name,
                "--rule",
                "omnicaliber/max-lines",
                "a.py",
            ]),
            status,
        );
    }
    let diff = compare(dir, 0);
    assert_eq!(diff["counts"]["resolved"], 0);
    assert_eq!(diff["counts"]["uncertain"], 1);
}
