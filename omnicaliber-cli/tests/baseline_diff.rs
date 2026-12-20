//! Baseline review is independent of source files and leaves both inputs intact.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::process::Command;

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
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&dir)
            .arg("baseline-diff")
            .arg(&old)
            .arg(&new)
            .args(["--output-format", format])
            .output()
            .unwrap()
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
