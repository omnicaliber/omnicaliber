//! One staged file must suffice to compare the project pins.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tempfile::TempDir;

const HOOK: &str = ".pre-commit-config.yaml";
const PROJECT: &str = "pyproject.toml";
const SCRIPT: &str = "rule.py";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn hook(rev: &str) -> String {
    format!(
        "repos:\n  - repo: https://github.com/omnicaliber/omnicaliber-pre-commit\n    rev: {rev}\n    hooks:\n      - id: omnicaliber\n"
    )
}

fn check(dir: &TempDir, path: &str, options: &Value, code: i32) -> Value {
    let config = common::only(
        json!({"rules":{"omnicaliber/version-pins":{"enabled":true,"options":options}}}),
    );
    fs::write(dir.path().join("omnicaliber.json"), config.to_string()).unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(dir.path()).kill_on_drop(true).args([
        "check",
        "--pre-commit",
        "--force-exclude",
        "--no-env-file",
        "--output-format",
        "json",
        "--",
        path,
    ]);
    let out = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(30), cmd.output())
                .await
                .unwrap_or_else(|_| panic!("timed out checking {path}"))
                .unwrap()
        });
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn staged_member_reads_the_other_pin() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK,PROJECT],[SCRIPT]]});
    fs::write(dir.path().join(HOOK), hook("v0.16.0")).unwrap();
    fs::write(
        dir.path().join(PROJECT),
        "[project]\ndependencies = ['other==1', 'OmniCaliber_worker == 0.13.0']",
    )
    .unwrap();
    for (path, other) in [(HOOK, PROJECT), (PROJECT, HOOK)] {
        let report = check(&dir, path, &options, 1);
        let finding = &report["artifacts"][0]["findings"][0];
        let message = finding["message"].as_str().unwrap();
        assert!(
            message.contains("0.16.0") && message.contains("0.13.0") && message.contains(other),
            "{report}"
        );
        assert!(finding["related"].to_string().contains(other), "{report}");
    }
    fs::write(
        dir.path().join(PROJECT),
        "[project]\ndependencies=['omnicaliber-worker==0.16.0']",
    )
    .unwrap();
    check(&dir, HOOK, &options, 0);
}

#[test]
fn installer_local_test_hook_and_script() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK,SCRIPT]]});
    let yaml = format!(
        "{}  - repo: local\n    hooks:\n      - id: test\n        additional_dependencies: [pytest, omnicaliber-worker==0.16.0]\n",
        hook("v0.16.0")
    );
    fs::write(dir.path().join(HOOK), &yaml).unwrap();
    fs::write(dir.path().join(SCRIPT),"#!/usr/bin/env python\n# /// script\n# dependencies = ['omnicaliber-worker==0.16.0']\n# ///\nraise Exception()").unwrap();
    check(&dir, SCRIPT, &options, 0);
    fs::write(dir.path().join(HOOK), yaml.replace("v0.16.0", "v0.15.0")).unwrap();
    let report = check(&dir, HOOK, &json!({}), 1);
    assert!(
        report["artifacts"][0]["findings"][0]["related"]
            .to_string()
            .contains("SameArtifact")
    );
    check(&dir, SCRIPT, &options, 1);
}

#[test]
fn exact_pins_with_extras_compare_across_all_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK,PROJECT,SCRIPT]]});
    fs::write(
        dir.path().join(HOOK),
        format!(
            "{}        additional_dependencies: ['omnicaliber-worker[msgpack]==0.16.0']\n",
            hook("v0.16.0")
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join(SCRIPT),
        "# /// script\n# dependencies = ['omnicaliber-worker[msgpack]==0.16.0']\n# ///\n",
    )
    .unwrap();
    let project = |suffix: &str| {
        fs::write(
            dir.path().join(PROJECT),
            format!("[project]\ndependencies = [\"OmniCaliber_worker{suffix}\"]"),
        )
        .unwrap();
    };
    project(" [msgpack, other-extra] == 0.16.0");
    check(&dir, HOOK, &options, 0);
    project("[msgpack]==0.15.0");
    for path in [PROJECT, SCRIPT, HOOK] {
        let report = check(&dir, path, &options, 1);
        assert_eq!(
            report["artifacts"][0]["findings"][0]["finding_code"],
            "mismatch"
        );
    }
    for suffix in [
        "[msgpack]>=0.16.0",
        "[msgpack]==0.16.0; python_version > '3.10'",
        "[msgpack,]==0.16.0",
        "[bad extra]==0.16.0",
        "[msgpack==0.16.0",
    ] {
        project(suffix);
        check(&dir, PROJECT, &options, 2);
    }
}

#[test]
fn installer_git_pin_with_extras_matches_the_worker_release() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[PROJECT]]});
    for (rev, code) in [("v0.16.0", 0), ("v0.15.0", 1), ("main", 2)] {
        fs::write(
            dir.path().join(PROJECT),
            format!(
                "[project]\ndependencies = [\n\
                 'omnicaliber-worker[msgpack]==0.16.0',\n\
                 'omnicaliber-pre-commit[foo] @ git+https://github.com/omnicaliber/omnicaliber-pre-commit@{rev}'\n]"
            ),
        )
        .unwrap();
        check(&dir, PROJECT, &options, code);
    }
}

#[test]
fn frozen_revisions_need_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = format!(
        "{}        additional_dependencies: [omnicaliber-worker==0.16.0]\n",
        hook(&format!("{SHA}  # frozen: v0.16.0"))
    );
    fs::write(dir.path().join(HOOK), yaml).unwrap();
    check(&dir, HOOK, &json!({}), 2);
    check(&dir, HOOK, &json!({"revisions":{(SHA):"0.16.0"}}), 0);
    check(&dir, HOOK, &json!({"revisions":{(SHA):"0.15.0"}}), 1);
}

#[test]
fn incomplete_inputs_preserve_independent_mismatches() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(HOOK),
        format!(
            "{}        additional_dependencies: [omnicaliber-worker-tools==1]\n",
            hook("v0.16.0")
        ),
    )
    .unwrap();
    check(&dir, HOOK, &json!({}), 0);
    let options = json!({"groups":[[HOOK,PROJECT]]});
    check(&dir, HOOK, &options, 2);
    fs::write(dir.path().join(PROJECT), [0xff]).unwrap();
    check(&dir, HOOK, &options, 2);
    for deps in [
        "dynamic=['dependencies']",
        "dependencies=['omnicaliber-worker>=0.15']",
        "dependencies=[",
    ] {
        fs::write(dir.path().join(PROJECT), format!("[project]\n{deps}")).unwrap();
        check(&dir, HOOK, &options, 2);
    }
    fs::write(dir.path().join(PROJECT),"[project]\ndependencies=['omnicaliber-worker==$VERSION','omnicaliber-pre-commit @ git+https://github.com/omnicaliber/omnicaliber-pre-commit@v0.13.0']").unwrap();
    let report = check(&dir, HOOK, &options, 2);
    assert_eq!(
        report["artifacts"][0]["findings"][0]["finding_code"], "mismatch",
        "{report}"
    );
}

#[test]
fn unresolved_staged_pin_keeps_both_peer_locations() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(HOOK), hook(SHA)).unwrap();
    fs::write(
        dir.path().join(PROJECT),
        "[project]\ndependencies=['omnicaliber-worker==0.16.0']",
    )
    .unwrap();
    fs::write(
        dir.path().join(SCRIPT),
        "# /// script\n# dependencies=['omnicaliber-worker==0.13.0']\n# ///",
    )
    .unwrap();
    let report = check(&dir, HOOK, &json!({"groups":[[HOOK,PROJECT,SCRIPT]]}), 2);
    let finding = &report["artifacts"][0]["findings"][0];
    assert_eq!(finding["finding_code"], "mismatch", "{report}");
    let related = finding["related"].to_string();
    assert!(
        related.contains(PROJECT) && related.contains(SCRIPT),
        "{report}"
    );
}

#[test]
fn malformed_hook_does_not_hide_a_valid_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = format!(
        "{}        additional_dependencies: [omnicaliber-worker==0.13.0]\n      - null\n",
        hook("v0.16.0")
    );
    fs::write(dir.path().join(HOOK), yaml).unwrap();
    let report = check(&dir, HOOK, &json!({}), 2);
    assert_eq!(
        report["artifacts"][0]["findings"][0]["finding_code"], "mismatch",
        "{report}"
    );
    assert!(report.to_string().contains("expected a hook mapping"));
}
