//! Baseline review is independent of source files and leaves both inputs intact.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

fn cli(dir: &Path, args: &[&str]) -> Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
            command.current_dir(dir).args(args).kill_on_drop(true);
            tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
                .await
                .unwrap_or_else(|_| panic!("timeout running {args:?}"))
                .unwrap()
        })
}

fn snapshot(text: &str) -> Value {
    let evaluation = json!({"check":"16:omnicaliber/test-", "semantics":"v1", "extraction":"v1",
        "scope":"source", "complete":true, "absence_complete":true});
    json!({"version":4,"entries":{"gone.md":{"version":1,"accepted":["id"],"revision":{
        "document":{"namespace":"path","id":"gone.md"},"snapshot":text,"representation":text,
        "evaluations":[evaluation.clone()],"failures":[],"occurrences":[{
            "id":"id","evaluation":evaluation,"anchors":[{"role":"primary","story":"body",
                "text":text,"occurrences":1}],"locations":[],"positions":[{"start":0,"end":1}],"message":"review me"
        }]
    }}}})
}

#[test]
fn review_text_json_invalid_inputs_and_read_only_contract() {
    let dir = std::env::temp_dir().join(format!("baseline-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("old.json");
    let new = dir.join("new.json");
    let old_bytes = serde_json::to_vec(&snapshot("old evidence")).unwrap();
    let new_bytes = serde_json::to_vec(&snapshot("new evidence")).unwrap();
    std::fs::write(&old, &old_bytes).unwrap();
    std::fs::write(&new, &new_bytes).unwrap();
    let run = |format: &str| {
        cli(
            &dir,
            &[
                "baseline-diff",
                "old.json",
                "new.json",
                "--output-format",
                format,
            ],
        )
    };
    let output = run("json");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["counts"],
        json!({"added":1,"removed":1,"unchanged":0})
    );
    assert_eq!(report["version"], 2);
    let summary = &report["rules"][0];
    assert_eq!(summary["groups"], json!([0]));
    assert_eq!(summary["affected_files"], 1);
    assert_eq!(summary["counts"], report["counts"]);
    assert_eq!(summary["observations"]["source_changed"], 2);
    assert_eq!(summary["observations"]["cause_unknown"], 2);
    assert_eq!(report["groups"][0]["rule"], "omnicaliber/test");
    let output = run("text");
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "affected files 1, +1 -1 (0 unchanged), starting at group 0",
        "Group 0:",
        "cause unknown",
        "source snapshot changed",
        "old evidence",
        "new evidence",
        "gone.md",
        "omnicaliber/test",
        "removed from baseline",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(std::fs::read(&old).unwrap(), old_bytes);
    assert_eq!(std::fs::read(&new).unwrap(), new_bytes);
    std::fs::write(&new, &old_bytes).unwrap();
    let output = run("text");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("1 unchanged"));
    assert!(!text.contains("old evidence"));
    for invalid in [
        "not json".into(),
        "{\"version\":3,\"entries\":{}}".into(),
        {
            let mut value = snapshot("bad");
            value["entries"]["gone.md"]["revision"]["failures"] = json!(["failed analysis"]);
            value.to_string()
        },
    ] {
        std::fs::write(&new, invalid).unwrap();
        let output = run("json");
        assert_eq!(output.status.code(), Some(2));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["version"], 2);
        assert!(report["error"].is_string());
        assert!(report.get("counts").is_none());
    }
    std::fs::remove_file(&new).unwrap();
    assert_eq!(run("json").status.code(), Some(2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unrelated_identity_changes_leave_regenerated_files_identical() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for file in ["a.md", "b.md", "c.md"] {
        fs::write(dir.join(file), "One — two.\n").unwrap();
    }
    let configure = |word: &str| {
        let config = json!({"rules":{
            "omnicaliber/no-em-dash":{"severity":"error"},
            "omnicaliber/preferred-terms":{"options":{"terms":{"utilize":word}}}
        }});
        fs::write(dir.join("omnicaliber.json"), config.to_string()).unwrap();
    };
    let check = |option: &str, name: &str| {
        let output = cli(
            dir,
            &[
                "check",
                "--no-env-file",
                option,
                name,
                "a.md",
                "b.md",
                "c.md",
            ],
        );
        assert!(output.status.success(), "{output:?}");
    };
    configure("use");
    check("--write-baseline", "old.json");
    let original = fs::read(dir.join("old.json")).unwrap();
    configure("employ");
    check("--baseline", "old.json");
    assert_eq!(fs::read(dir.join("old.json")).unwrap(), original);
    check("--write-baseline", "new.json");
    assert_eq!(fs::read(dir.join("new.json")).unwrap(), original);
    let text =
        String::from_utf8(cli(dir, &["baseline-diff", "old.json", "new.json"]).stdout).unwrap();
    assert!(
        text.contains("3 unchanged") && !text.contains("preferred-terms"),
        "{text}"
    );
    fs::write(dir.join("b.md"), "One — two.\n\nutilize\n").unwrap();
    check("--write-baseline", "mixed.json");
    let text =
        String::from_utf8(cli(dir, &["baseline-diff", "old.json", "mixed.json"]).stdout).unwrap();
    assert!(
        text.contains("1 added, 0 removed from baseline, 3 unchanged"),
        "{text}"
    );
    assert!(text.contains("omnicaliber/preferred-terms") && text.contains("b.md"));
    assert!(text.contains("cause unknown") && text.contains("recorded only in new baseline"));
    assert!(!text.contains("identity changed"));
}

#[test]
fn group_repeated_scope_changes_but_keep_file_overrides_and_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (name, changed) in [("old.json", false), ("new.json", true)] {
        let mut data = snapshot("same");
        let template = data["entries"]
            .as_object_mut()
            .unwrap()
            .remove("gone.md")
            .unwrap();
        for file in ["a.md", "b.md", "override.md"] {
            let mut entry = template.clone();
            let rev = &mut entry["revision"];
            rev["document"]["id"] = json!(file);
            if changed {
                let version = if file == "override.md" {
                    "custom"
                } else {
                    "v2"
                };
                rev["evaluations"][0]["semantics"] = json!(version);
                rev["occurrences"][0]["evaluation"]["semantics"] = json!(version);
            }
            data["entries"][file] = entry;
        }
        fs::write(dir.join(name), data.to_string()).unwrap();
    }
    let output = cli(dir, &["baseline-diff", "old.json", "new.json"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("3 added, 3 removed from baseline, 0 unchanged"),
        "{text}"
    );
    assert_eq!(text.matches("semantics").count(), 2, "{text}");
    assert!(text.contains(r#""omnicaliber/test" (files: 2): semantics "v1" -> "v2""#));
    assert!(text.contains(r#"(files: 1): semantics "v1" -> "custom""#));
    assert!(!text.contains("Evaluation {") && !text.contains("extraction"));
    let output = cli(
        dir,
        &[
            "baseline-diff",
            "old.json",
            "new.json",
            "--output-format",
            "json",
        ],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let scopes = report["scope_changes"].as_array().unwrap();
    assert_eq!(scopes.len(), 3);
    let custom = scopes
        .iter()
        .find(|s| s["new_file"] == "override.md")
        .unwrap();
    assert_eq!(custom["old"][0]["semantics"], "v1");
    assert_eq!(custom["new"][0]["semantics"], "custom");
    assert_eq!(custom["new"][0]["extraction"], "v1");
    assert_eq!(report["uncertain"], true);
}

#[test]
fn competing_scopes_and_missing_values_do_not_imply_a_transition() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (name, extra, setting) in [("old.json", "first", ""), ("new.json", "second", "known")] {
        let mut data = snapshot("same");
        let scopes = data["entries"]["gone.md"]["revision"]["evaluations"]
            .as_array_mut()
            .unwrap();
        let mut other = scopes[0].clone();
        other["semantics"] = json!(extra);
        scopes.push(other.clone());
        other["check"] = json!("caller/other");
        other["semantics"] = json!(setting);
        scopes.push(other.clone());
        other["check"] = json!("16:omnicaliber/test+part");
        scopes.push(other);
        fs::write(dir.join(name), data.to_string()).unwrap();
    }
    let output = cli(dir, &["baseline-diff", "old.json", "new.json"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("only in old") && text.contains("first"),
        "{text}"
    );
    assert!(text.contains("only in new") && text.contains("second"));
    assert!(text.contains(r#""caller/other" (files: 1): semantics unknown on one side"#));
    assert!(text.contains(r#""omnicaliber/test" / "part" (files: 1)"#));
    assert!(!text.contains("16:omnicaliber/test"));
    assert!(!text.contains(" -> "));
}

#[test]
fn one_sided_checks_count_each_file_once_per_side() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (name, old) in [("old.json", true), ("new.json", false)] {
        let mut data = snapshot("same");
        let template = data["entries"]
            .as_object_mut()
            .unwrap()
            .remove("gone.md")
            .unwrap();
        for file in ["a.md", "b.md", "c.md"] {
            let mut entry = template.clone();
            let rev = &mut entry["revision"];
            rev["document"]["id"] = json!(file);
            if old == (file != "c.md") {
                let scopes = rev["evaluations"].as_array_mut().unwrap();
                for setting in ["common", file] {
                    let mut extra = scopes[0].clone();
                    extra["check"] = json!("caller/extra");
                    extra["scope"] = json!(setting);
                    scopes.push(extra);
                }
            }
            data["entries"][file] = entry;
        }
        fs::write(dir.join(name), data.to_string()).unwrap();
    }
    let args = ["baseline-diff", "old.json", "new.json"];
    let output = cli(dir, &args);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.matches("caller/extra").count(), 2, "{text}");
    assert!(
        text.contains("(files: 2): recorded only in old baseline"),
        "{text}"
    );
    assert!(
        text.contains("(files: 1): recorded only in new baseline"),
        "{text}"
    );
    let output = cli(dir, &[&args[..], &["--output-format", "json"]].concat());
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let changes = report["scope_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    for change in changes {
        let side = if change["old_file"] == "c.md" {
            "new"
        } else {
            "old"
        };
        let scopes = change[side].as_array().unwrap();
        assert_eq!(scopes.len(), 3);
        assert!(
            scopes
                .iter()
                .any(|scope| scope["scope"] == change["old_file"])
        );
    }
}
