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
            Command::new(CLI).args([
                "check",
                "--save-run",
                name,
                "--output-format",
                "sarif",
                "outside.md",
            ]),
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
    let mut repeated: Value = serde_json::from_slice(&fs::read(dir.join("new")).unwrap()).unwrap();
    repeated["artifacts"][0]["has_directives"] = json!(true);
    fs::write(dir.join("new"), repeated.to_string()).unwrap();
    let ambiguous = compare_text(dir, "old");
    assert!(
        ambiguous.contains("ambiguous match") && !ambiguous.contains("cannot confirm absence"),
        "{ambiguous}"
    );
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

fn save_two_files(dir: &Path) -> Value {
    fs::write(
        dir.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    )
    .unwrap();
    fs::write(dir.join("a.md"), "Alpha — beta.").unwrap();
    fs::write(dir.join("clean.md"), "Fine.").unwrap();
    invoke(
        dir,
        Command::new(CLI).args(["check", "--save-run", "old", "a.md", "clean.md"]),
        1,
    );
    serde_json::from_slice(&fs::read(dir.join("old")).unwrap()).unwrap()
}

fn compare_text(dir: &Path, base: &str) -> String {
    String::from_utf8(invoke(
        dir,
        Command::new(CLI).args(["run-diff", base, "new"]),
        0,
    ))
    .unwrap()
}

#[test]
fn report_route_loss_alongside_changed_skips() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let old = save_two_files(dir);
    let mut extra = old["artifacts"][1].clone();
    extra["skipped"] = json!([{"rule":"other","reason":"disabled"}]);
    let mut routed = old.clone();
    routed["artifacts"].as_array_mut().unwrap().push(extra);
    fs::write(dir.join("routed"), routed.to_string()).unwrap();
    fs::write(dir.join("new"), old.to_string()).unwrap();
    let fewer = compare_text(dir, "routed");
    assert!(
        fewer.contains(r#"artifact_scope "clean.md" routes: 2 -> 1"#),
        "{fewer}"
    );
    assert!(fewer.contains("disabled"), "{fewer}");
}

#[test]
fn retain_valid_results_and_explain_lost_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let old = save_two_files(dir);
    let check = |new: &Value, status| {
        fs::write(dir.join("new"), new.to_string()).unwrap();
        compare(dir, status)
    };
    let mut new = old.clone();
    new["artifacts"] = json!([]);
    let excluded = check(&new, 0);
    assert!(compare_text(dir, "old").contains(r#"artifact_removed "clean.md" routes: 1 -> 0"#));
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
    let lost = compare_text(dir, "old");
    for detail in ["rule_removed", "disabled", "uncertain old"] {
        assert!(lost.contains(detail), "{lost}");
    }
    assert!(
        lost.contains("cannot confirm absence (new rule selection missing, skipped)")
            && lost.find("uncertain old") < lost.find("rule_removed"),
        "{lost}"
    );
    let same = compare_text(dir, "new");
    assert_eq!(same.lines().count(), 3, "{same}");
    let evidence: Value = serde_json::from_slice(&invoke(
        dir,
        Command::new(CLI).args(["run-diff", "new", "new", "--output-format", "json"]),
        0,
    ))
    .unwrap();
    assert!(evidence["coverage"].to_string().contains("disabled"));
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
    let failure = compare_text(dir, "old");
    for detail in [
        "1 new",
        "1 uncertain",
        r#"command "failed", "partial", gate "error""#,
        "extractor failed",
    ] {
        assert!(failure.contains(detail), "{failure}");
    }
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
    assert!(compare_text(dir, "old").contains("cannot confirm absence (tool version changed)"));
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
                "check",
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

fn link_run(dir: &Path, name: &str, text: &str, status: i32) {
    let project = dir.join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("p.json"),
        r#"{"projects":[{"name":"p","root":".","revision":"working-tree"}]}"#,
    )
    .unwrap();
    fs::write(
        project.join("c.json"),
        r#"{"project":"p.json","rules":{"omnicaliber/references-exist":{"enabled":true}}}"#,
    )
    .unwrap();
    fs::write(project.join("b.md"), "hi").unwrap();
    fs::write(project.join("a.md"), text).unwrap();
    invoke(
        &project,
        Command::new(CLI).args([
            "check",
            "--no-env-file",
            "--no-cache",
            "--config",
            "c.json",
            "--save-run",
            &format!("../{name}"),
            "a.md",
            "b.md",
        ]),
        status,
    );
}

#[test]
fn compare_links_after_removing_the_project() {
    let broken = "[x](gone.md)";
    for (head, create, reason, added) in [
        ("[x](b.md)", false, "removed", 0),
        ("plain text", false, "removed", 0),
        ("[x](other.md)", false, "removed", 1),
        (broken, true, "target_verified", 0),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        link_run(dir, "old", broken, 1);
        if create {
            fs::write(dir.join("project/gone.md"), "created").unwrap();
        }
        link_run(dir, "new", head, added);
        fs::remove_dir_all(dir.join("project")).unwrap();
        let diff = compare(dir, 0);
        assert_eq!(
            diff["counts"],
            json!({"resolved":1,"uncertain":0,"new":added,"unchanged":0,"changed":0}),
            "{diff}"
        );
        assert_eq!(diff["findings"][0]["resolution"], reason);
        assert_eq!(diff["old"]["gate"], "findings");
        assert_eq!(
            diff["new"]["gate"],
            if added == 1 { "findings" } else { "clean" }
        );
        let text = compare_text(dir, "old");
        assert!(text.starts_with(&format!(
            "{added} new, 1 resolved, 0 changed, 0 unchanged, 0 uncertain"
        )));
        assert!(text.contains(reason));
        if added == 1 {
            assert!(text.contains("other.md"));
        }
    }
}

#[test]
fn links_require_complete_comparable_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    link_run(dir, "old", "[x](gone.md)", 1);
    link_run(dir, "new", "[y](other.md)", 1);
    let new: Value = serde_json::from_slice(&fs::read(dir.join("new")).unwrap()).unwrap();
    for (pointer, value) in [
        ("/links", Value::Null),
        ("/links/configuration", json!("different")),
        ("/links/from/path", json!("different.md")),
        ("/links/occurrences", json!([])),
        ("/links/snapshot", json!("unaccounted")),
        ("/has_directives", json!(true)),
        ("/skipped", json!([{"rule":"omnicaliber/references-exist"}])),
        ("/failures", json!([{"reason":"inventory incomplete"}])),
        (
            "/revision",
            json!({"failures":["extraction failed"],"evaluations":[]}),
        ),
        ("/completed", json!([])),
    ] {
        let mut altered = new.clone();
        let artifact = &mut altered["artifacts"][0];
        if pointer == "/skipped" {
            artifact["skipped"] = value;
        } else {
            *artifact.pointer_mut(pointer).unwrap() = value;
        }
        fs::write(dir.join("new"), altered.to_string()).unwrap();
        let diff = compare(dir, 0);
        assert_eq!(diff["counts"]["uncertain"], 1, "{pointer}");
        assert_eq!(diff["counts"]["resolved"], 0);
        assert_eq!(diff["counts"]["new"], 1);
    }
    let mut dropped = new;
    dropped["artifacts"].as_array_mut().unwrap().remove(0);
    fs::write(dir.join("new"), dropped.to_string()).unwrap();
    assert_eq!(compare(dir, 0)["counts"]["uncertain"], 1);
}

#[test]
fn changed_context_and_duplicate_destinations_do_not_prove_repair() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    link_run(dir, "old", "[x](gone.md)", 1);
    fs::write(dir.join("project/unrelated.md"), "unrelated").unwrap();
    link_run(dir, "new", "edited [y](gone.md)", 1);
    let diff = compare(dir, 0);
    assert_eq!(diff["counts"]["uncertain"], 1);
    assert_eq!(diff["counts"]["new"], 1);
    link_run(dir, "old", "[x](gone.md) and [y](gone.md)", 1);
    link_run(dir, "new", "no links", 0);
    assert_eq!(compare(dir, 0)["counts"]["uncertain"], 2);
}

#[test]
fn a_suppressed_link_is_still_uncertain() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    link_run(dir, "old", "[x](gone.md)", 1);
    link_run(
        dir,
        "new",
        "<!-- omnicaliber-disable-next-line omnicaliber/references-exist: pending -->\n[x](gone.md)",
        0,
    );
    let diff = compare(dir, 0);
    assert_eq!(diff["new"]["gate"], "clean");
    assert_eq!(diff["counts"]["uncertain"], 1);
    assert_eq!(diff["counts"]["resolved"], 0);
}

#[cfg(unix)]
#[test]
fn an_inventory_gap_blocks_removal_even_with_no_links_left() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    link_run(dir, "old", "[x](gone.md)", 1);
    // A literal backslash is a valid Unix filename but cannot enter the inventory.
    fs::write(dir.join(r"project/bad\name"), "gap").unwrap();
    link_run(dir, "new", "no links left", 2);
    let diff = compare(dir, 0);
    assert_eq!(diff["new"]["gate"], "error");
    assert_eq!(diff["counts"]["uncertain"], 1);
    assert_eq!(diff["counts"]["resolved"], 0);
}

#[test]
fn a_broken_replacement_outside_the_usage_line_counts_as_new() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    link_run(dir, "old", "[x][id]\n\n[id]: gone.md", 1);
    link_run(dir, "new", "[x][id]\n\n[id]: other.md", 1);
    let diff = compare(dir, 0);
    assert_eq!(diff["counts"]["resolved"], 1);
    assert_eq!(diff["counts"]["new"], 1);
    assert_eq!(diff["findings"][0]["resolution"], "removed");
    assert!(
        compare_text(dir, "old")
            .starts_with("1 new, 1 resolved, 0 changed, 0 unchanged, 0 uncertain")
    );
}

#[test]
fn repaired_project_link_needs_project_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("omnicaliber.json"),
        r#"{"project":"project.json","rules":{"omnicaliber/references-exist":{}}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("project.json"),
        r#"{"projects":[{"name":"local","root":".","revision":"test"}]}"#,
    )
    .unwrap();
    fs::write(dir.join("guide.md"), "[Help](help.md)\n").unwrap();
    invoke(
        dir,
        Command::new(CLI).args(["check", "--save-run", "old", "guide.md"]),
        1,
    );
    fs::write(dir.join("help.md"), "# Help\n").unwrap();
    invoke(
        dir,
        Command::new(CLI).args(["check", "--save-run", "new", "guide.md"]),
        0,
    );
    let verified = compare_text(dir, "old");
    assert!(
        verified.contains("1 resolved") && verified.contains("link resolution: target_verified"),
        "{verified}"
    );
    for name in ["old", "new"] {
        let path = dir.join(name);
        let mut report: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        report["artifacts"][0]
            .as_object_mut()
            .unwrap()
            .remove("links");
        fs::write(path, report.to_string()).unwrap();
    }
    let text = compare_text(dir, "old");
    assert!(
        text.contains("1 uncertain") && text.contains("gate \"clean\""),
        "{text}"
    );
    assert!(text.contains("uncertain old \"guide.md\"") && text.contains("\n  cannot confirm absence (dependency scope extends beyond this artifact or is unknown"), "{text}");
}

#[test]
fn summarize_members_without_hiding_losses_or_failures() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut old = save_two_files(dir);
    old["artifacts"][0]["findings"] = json!([]);
    let members: Vec<_> = (0..100)
        .map(|i| json!({"path":format!("{i:02}.md"), "snapshot":{"digest":"original"}}))
        .collect();
    old["file_sets"] = json!([{"rule":"project/docs","sets":{"pages":{"files":["*.md"],"complete":true,"members":members}},"failures":[]}]);
    fs::write(dir.join("old"), old.to_string()).unwrap();
    let mut new = old.clone();
    let set = &mut new["file_sets"][0]["sets"]["pages"];
    set["complete"] = json!(false);
    let rows = set["members"].as_array_mut().unwrap();
    rows.drain(..7);
    rows[0]["snapshot"]["digest"] = json!("replacement");
    rows.push(json!({"path":"extra.md","error":"permission denied"}));
    fs::write(dir.join("new"), new.to_string()).unwrap();
    let text = compare_text(dir, "old");
    for expected in [
        "file set \"project/docs\" \"pages\"",
        "7 removed",
        "(2 omitted)",
        "1 changed: \"07.md\"",
        "1 added: \"extra.md\"",
        "permission denied",
        "complete: true -> false",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    for hidden in ["original", "replacement", "99.md", "06.md"] {
        assert!(!text.contains(hidden), "{text}");
    }
    assert_eq!(compare_text(dir, "new").lines().count(), 3);
    let diff = compare(dir, 0);
    assert_eq!(diff["coverage"][0]["old"], old["file_sets"]);
    assert_eq!(diff["coverage"][0]["new"], new["file_sets"]);
}

#[test]
fn distinguish_target_outcomes_with_the_same_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut report = save_two_files(dir);
    report["completion"] = json!("partial");
    report["gate"] = json!("error");
    for (side, target, status) in [
        ("old", "first.md", "inconclusive"),
        ("new", "second.md", "failed"),
    ] {
        report["artifacts"][1]["outcomes"] = json!([{
            "rule":"project/links", "input":"docs", "target":target,
            "status":status, "reason":"unavailable"
        }]);
        fs::write(dir.join(side), report.to_string()).unwrap();
    }
    let text = compare_text(dir, "old");
    for line in [
        r#"old "clean.md" outcome "project/links" input="docs" target="first.md" status="inconclusive" "unavailable""#,
        r#"new "clean.md" outcome "project/links" input="docs" target="second.md" status="failed" "unavailable""#,
    ] {
        assert!(text.contains(line), "{text}");
    }
}
