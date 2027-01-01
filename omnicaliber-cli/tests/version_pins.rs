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
    scan(dir, &[path], options, code)
}

fn scan(dir: &TempDir, paths: &[&str], options: &Value, code: i32) -> Value {
    let config = common::only(
        json!({"rules":{"omnicaliber/version-pins":{"enabled":true,"options":options}}}),
    );
    run_config(dir, paths, &config, &[], code)
}

fn run_config(dir: &TempDir, paths: &[&str], config: &Value, flags: &[&str], code: i32) -> Value {
    fs::write(dir.path().join("omnicaliber.json"), config.to_string()).unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(dir.path()).arg("check");
    cmd.args(flags);
    if paths != ["."] && flags.is_empty() {
        cmd.arg("--pre-commit");
    }
    cmd.args([
        "--force-exclude",
        "--no-env-file",
        "--output-format",
        "json",
        "--",
    ])
    .args(paths);
    let out = run(&mut cmd, code);
    serde_json::from_slice(&out.stdout).unwrap()
}

fn run(cmd: &mut tokio::process::Command, code: i32) -> std::process::Output {
    cmd.kill_on_drop(true);
    let out = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(30), cmd.output())
                .await
                .unwrap_or_else(|_| panic!("timed out running {cmd:?}"))
                .unwrap()
        });
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    out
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

fn script(version: &str) -> String {
    format!("# /// script\n# dependencies=['omnicaliber-worker=={version}']\n# ///\n")
}

fn findings(report: &Value) -> Vec<&Value> {
    report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["findings"].as_array().unwrap())
        .collect()
}

#[test]
fn each_group_reports_every_release_once_for_any_selection() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK,SCRIPT,"other.py"]]});
    fs::write(dir.path().join(HOOK), hook("v0.17.0")).unwrap();
    for (first, second) in [
        ("0.17.0", "0.16.0"),
        ("0.16.0", "0.16.0"),
        ("0.16.0", "0.15.0"),
    ] {
        fs::write(dir.path().join(SCRIPT), script(first)).unwrap();
        fs::write(dir.path().join("other.py"), script(second)).unwrap();
        for paths in [
            &[SCRIPT][..],
            &[SCRIPT, "other.py"],
            &[HOOK, SCRIPT, "other.py"],
            &["."],
        ] {
            let report = scan(&dir, paths, &options, 1);
            let found = findings(&report);
            assert_eq!(found.len(), 1, "{report}");
            let message = found[0]["message"].as_str().unwrap();
            for part in [
                "0.17.0",
                first,
                second,
                ".pre-commit-config.yaml:3",
                "rule.py:2",
                "other.py:2",
            ] {
                assert_eq!(message.matches(part).count(), 1, "{message}");
            }
            assert_eq!(found[0]["related"].as_array().unwrap().len(), 2);
        }
    }
}

#[test]
fn dependency_groups_check_includes_without_repeating_pins() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK,PROJECT]]});
    fs::write(dir.path().join(HOOK), hook("v0.17.0")).unwrap();
    let project = |body: &str| {
        fs::write(
            dir.path().join(PROJECT),
            format!("[dependency-groups]\n{body}"),
        )
        .unwrap();
    };
    project("dev = ['omnicaliber-worker==0.17.0']");
    check(&dir, PROJECT, &options, 0);
    project(
        "dev = [{include-group='test-tools'}, {include-group='Test.Tools'}]\nTest_Tools = ['omnicaliber-worker==0.16.0']",
    );
    let report = check(&dir, HOOK, &options, 1);
    assert_eq!(
        findings(&report)[0]["message"]
            .as_str()
            .unwrap()
            .matches("pyproject.toml:3")
            .count(),
        1
    );
    for body in [
        "dev=[]",
        "dev=['omnicaliber-worker>=0.16']",
        "dev=[{include-group='missing'}]",
        "dev=[{include-group='dev'}]",
        "dev=[]\nDEV=[]",
        "dev=[{other='foo'}]",
    ] {
        project(body);
        check(&dir, PROJECT, &options, 2);
        project(&format!("{body}\nci=['omnicaliber-worker==0.16.0']"));
        assert_eq!(
            findings(&check(
                &dir,
                PROJECT,
                &options,
                if body == "dev=[]" { 1 } else { 2 }
            ))
            .len(),
            1
        );
    }
}

#[test]
fn malformed_group_requirements_keep_valid_pins_from_either_file() {
    let dir = tempfile::tempdir().unwrap();
    let lock = "rule.py.lock";
    let options = json!({"groups":[[PROJECT, lock]]});
    fs::write(
        dir.path().join(lock),
        "[[package]]\nname='omnicaliber-worker'\nversion='0.17.0'",
    )
    .unwrap();
    for (entry, version, code) in [
        ("pytest>=8", "0.17.0", 0),
        ("pytest>=8,", "0.17.0", 0),
        ("example===legacy", "0.17.0", 0),
        ("pytest (>=8,<10,); python_version > \"3.10\"", "0.17.0", 0),
        ("pytest,", "0.17.0", 2),
        ("pytest>=8,,", "0.17.0", 2),
        ("", "0.17.0", 2),
        ("==0.18.0", "0.17.0", 2),
        ("pytest>=", "0.16.0", 2),
    ] {
        fs::write(
            dir.path().join(PROJECT),
            format!("[dependency-groups]\ndev=['{entry}', 'omnicaliber-worker=={version}']"),
        )
        .unwrap();
        for path in [PROJECT, lock] {
            let report = check(&dir, path, &options, code);
            if code == 2 {
                assert!(report.to_string().contains("dev[0]"), "{report}");
            }
            assert_eq!(findings(&report).len(), usize::from(version != "0.17.0"));
        }
    }
}

#[test]
fn project_lock_compares_the_unique_resolution_from_either_member() {
    let dir = tempfile::tempdir().unwrap();
    let lock = "app/uv.lock";
    let config = common::only(json!({"rules":{"omnicaliber/version-pins":{
        "options":{"groups":[[PROJECT, lock]]}
    }}}));
    let explicit = |member, code| run_config(&dir, &[member], &config, &["--no-ignore"], code);
    fs::create_dir(dir.path().join("app")).unwrap();
    fs::write(
        dir.path().join(PROJECT),
        "[project]\ndependencies=['omnicaliber-worker==0.17.0']",
    )
    .unwrap();
    let path = dir.path().join(lock);
    explicit(PROJECT, 2);
    let package = "[[package]]\nname='OmniCaliber_worker'\nversion='0.17.0'\n";
    let source = format!(
        "version=1\n[[package]]\nname='app'\ndependencies=[{{name='omnicaliber-worker'}}]\n{package}"
    );
    fs::write(&path, &source).unwrap();
    for member in [PROJECT, lock] {
        assert_eq!(
            explicit(member, 0)["artifacts"].as_array().unwrap().len(),
            1
        );
    }
    fs::write(&path, source.replace("0.17.0", "0.16.0")).unwrap();
    run_config(&dir, &[lock], &config, &[], 1);
    for member in [PROJECT, lock] {
        let report = explicit(member, 1);
        assert!(
            findings(&report)[0]["message"]
                .as_str()
                .unwrap()
                .contains("0.16.0 at app/uv.lock:7"),
            "{report}"
        );
    }
    for invalid in [
        "[[package".to_owned(),
        format!("{source}{package}"),
        source.replace("OmniCaliber_worker", "other"),
        source.replace("'0.17.0'", "17"),
    ] {
        fs::write(&path, invalid).unwrap();
        explicit(PROJECT, 2);
    }
}

#[test]
fn lock_only_edits_compare_resolved_packages_and_keep_peer_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let lock = "rule.py.lock";
    let options = json!({"groups":[[HOOK,SCRIPT,lock]]});
    fs::write(dir.path().join(HOOK), hook("v0.17.0")).unwrap();
    fs::write(dir.path().join(SCRIPT), script("0.17.0")).unwrap();
    let path = dir.path().join(lock);
    let package = "[[package]]\nname='omnicaliber-worker'\nversion='0.16.0'\n";
    let stale = format!(
        "version=1\n[manifest]\nrequirements=[{{name='omnicaliber-worker',specifier='==0.17.0'}}]\n{package}"
    );
    fs::write(&path, stale.replace("0.16.0", "0.17.0")).unwrap();
    check(&dir, lock, &options, 0);
    fs::write(&path, &stale).unwrap();
    for selection in [lock, SCRIPT, "."] {
        let report = check(&dir, selection, &options, 1);
        let found = findings(&report);
        assert_eq!(found.len(), 1);
        assert!(
            found[0]["message"]
                .as_str()
                .unwrap()
                .contains("uv lock --script rule.py")
        );
        assert!(
            found[0]["message"]
                .as_str()
                .unwrap()
                .contains("0.16.0 at rule.py.lock:6")
        );
    }
    fs::write(dir.path().join(SCRIPT), script("0.15.0")).unwrap();
    for bytes in [
        vec![0xff],
        b"version=1".to_vec(),
        format!("{stale}{package}").into_bytes(),
        stale.replace("omnicaliber-worker", "other").into_bytes(),
    ] {
        fs::write(&path, bytes).unwrap();
        let report = check(&dir, SCRIPT, &options, 2);
        let found = findings(&report);
        assert_eq!(found.len(), 1);
        assert!(!found[0]["message"].as_str().unwrap().contains("0.16.0"));
    }
}

#[test]
fn explain_example_runs_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(dir.path())
        .args(["rule", "explain", "omnicaliber/version-pins"]);
    let output = run(&mut cmd, 0);
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains(r#""groups": [[".pre-commit-config.yaml", "rules.py"]]"#));
    let config: Value =
        serde_json::from_str(help.lines().find(|line| line.starts_with('{')).unwrap()).unwrap();
    fs::write(dir.path().join(HOOK), hook("v0.17.0")).unwrap();
    fs::write(dir.path().join("rules.py"), script("0.16.0")).unwrap();
    let report = run_config(&dir, &[HOOK], &config, &[], 1);
    assert!(
        findings(&report)
            .iter()
            .any(|f| f["finding_code"] == "mismatch")
    );
}

#[test]
fn independent_groups_keep_their_own_locations() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({"groups":[[HOOK, PROJECT], ["other.yaml", SCRIPT]]});
    for path in [HOOK, "other.yaml"] {
        fs::write(dir.path().join(path), hook("v0.17.0")).unwrap();
    }
    fs::write(dir.path().join(PROJECT), "[project]\ndependencies=['omnicaliber-worker==0.16.0','omnicaliber-worker[extra]==0.16.0']").unwrap();
    fs::write(dir.path().join(SCRIPT), script("0.16.0")).unwrap();
    let report = check(&dir, ".", &options, 1);
    let found = findings(&report);
    assert_eq!(found.len(), 2);
    let messages = found
        .iter()
        .map(|f| f["message"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|m| m.contains(HOOK)
        && m.matches("pyproject.toml:2").count() == 1
        && !m.contains(SCRIPT)));
    assert!(
        messages
            .iter()
            .any(|m| m.contains("other.yaml") && m.contains(SCRIPT) && !m.contains(PROJECT))
    );
}

#[test]
fn baseline_accepts_each_checked_anchor_of_a_shared_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(HOOK), hook("v0.17.0")).unwrap();
    fs::write(dir.path().join(SCRIPT), script("0.16.0")).unwrap();
    let config = common::only(
        json!({"rules":{"omnicaliber/version-pins":{"enabled":true,"options":{"groups":[[HOOK,SCRIPT]]}}}}),
    );
    run_config(
        &dir,
        &[HOOK, SCRIPT],
        &config,
        &["--write-baseline", "base.json"],
        0,
    );
    for paths in [&[HOOK, SCRIPT][..], &[SCRIPT], &[SCRIPT, HOOK]] {
        let report = run_config(&dir, paths, &config, &["--baseline", "base.json"], 0);
        assert!(findings(&report).is_empty(), "{report}");
    }
}

#[test]
fn clean_policy_requires_a_matching_pin_group() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let rule = "omnicaliber/version-pins";
    let config =
        json!({"rules":{(rule):{"enabled":true,"options":{"groups":[[HOOK,PROJECT,"uv.lock"]]}}}});
    run(
        tokio::process::Command::new("git")
            .current_dir(root)
            .args(["init", "-q"]),
        0,
    );
    fs::create_dir(root.join("nested")).unwrap();
    let case = |suite: &str, path: &str, version: &str, code| {
        let spec = json!({"config":"config.json","cases":[{
            "name":"pins","rules":[rule],"check":[path],
            "files":[
                {"path":path,"text":hook("v1.2.3")},
                {"path":PROJECT,"text":"[project]\ndependencies=['omnicaliber-worker==1.2.3']"},
                {"path":"uv.lock","text":format!("[[package]]\nname='omnicaliber-worker'\nversion='{version}'\n")}
            ],
            "expect":[{"rule":rule,"lines":[]}]
        }]});
        fs::write(
            root.join(suite).with_file_name("config.json"),
            config.to_string(),
        )
        .unwrap();
        fs::write(root.join(suite), spec.to_string()).unwrap();
        let out = run(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["test", "--verbose", suite]),
            code,
        );
        String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
    };
    case("suite.json", HOOK, "1.2.3", 0);
    let stale = case("suite.json", HOOK, "1.2.4", 1);
    assert!(stale.contains("OmniCaliber pins disagree"), "{stale}");
    for (suite, path) in [("nested/suite.json", HOOK), ("suite.json", "other.yaml")] {
        let log = case(suite, path, "1.2.4", 1);
        assert!(
            log.contains("no confirmed targets (no pin group for this path)"),
            "{log}"
        );
    }
}

#[test]
fn unrelated_yaml_has_empty_pin_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let rule = "omnicaliber/version-pins";
    let config = common::only(json!({"rules":{(rule):{"enabled":true}}}));
    fs::write(dir.path().join("other.yaml"), hook("v1.2.3")).unwrap();
    let report = run_config(&dir, &["other.yaml"], &config, &["--rule-coverage"], 0);
    assert!(findings(&report).is_empty(), "{report}");
    let row = &report["rule_coverage"][rule];
    assert_eq!(row["status"], "empty", "{row}");
    assert_eq!(row["empty"], 1);
    assert_eq!(row["completed"], 0);
}

fn workflows(dir: &TempDir, paths: &[&str], code: i32) -> Value {
    let config = common::only(json!({"rules":{
        "omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":[{
            "action":"oven-sh/setup-bun","input":"bun-version","file":".tool-versions","tool":"bun"
        }]}},
        "omnicaliber/unused-suppression":{"enabled":true}
    }}));
    run_config(dir, paths, &config, &[], code)
}

fn steps(values: &[&str]) -> String {
    use std::fmt::Write;
    let mut yaml = String::from("steps:\n");
    for value in values {
        writeln!(
            yaml,
            "  - uses: oven-sh/setup-bun@v2\n    with:\n      bun-version: {value}"
        )
        .unwrap();
    }
    yaml
}

fn check_pins(
    dir: &TempDir,
    pins: &Value,
    paths: &[&str],
    format: &str,
    code: i32,
) -> std::process::Output {
    let config = common::only(json!({"rules":{
        "omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":pins}}
    }}));
    fs::write(dir.path().join("omnicaliber.json"), config.to_string()).unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(dir.path())
        .args(["check", "--no-env-file", "--output-format", format, "--"])
        .args(paths);
    run(&mut cmd, code)
}

#[test]
fn shared_project_error_keeps_every_failed_workflow_input() {
    let dir = tempfile::tempdir().unwrap();
    let pin = json!([{"action":"actions/setup-node","input":"node-version","file":".nvmrc"}]);
    let paths = ["ci.yml", "build.yml"];
    let step = "  - uses: actions/setup-node@v4\n    with:\n      node-version: 24.12.0\n";
    for (path, count) in paths.into_iter().zip([2, 3]) {
        fs::write(
            dir.path().join(path),
            format!("steps:\n{}", step.repeat(count)),
        )
        .unwrap();
    }
    let source = dir.path().join(".nvmrc");
    for (format, cause) in [
        ("text", "cannot read project version"),
        ("json", "expected one X, X.Y or X.Y.Z version"),
    ] {
        if format == "json" {
            fs::write(&source, "v24.12.0").unwrap();
        }
        let out = check_pins(&dir, &pin, &paths, format, 2);
        let errors = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            errors.matches(&format!(".nvmrc: {cause}")).count(),
            1,
            "{errors}"
        );
        for at in [
            "ci.yml:4:",
            "ci.yml:7:",
            "build.yml:4:",
            "build.yml:7:",
            "build.yml:10:",
        ] {
            assert_eq!(
                errors.matches(&format!("affected input at {at}")).count(),
                1,
                "{errors}"
            );
        }
        if format == "json" {
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            let failures: Vec<_> = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|a| a["failures"].as_array().unwrap())
                .collect();
            assert_eq!(failures.len(), 5, "{report}");
            for failure in failures {
                assert_eq!(failure["status"], "failed");
                assert!(failure["location"]["line"].is_number());
                assert!(failure["message"].as_str().unwrap().contains(".nvmrc"));
            }
        }
    }
    fs::write(source, "24.12.1").unwrap();
    let out = check_pins(&dir, &pin, &paths, "text", 1);
    assert_eq!(
        String::from_utf8(out.stdout)
            .unwrap()
            .matches("sets node-version")
            .count(),
        5
    );
}

#[cfg(unix)]
#[test]
fn a_workflow_filename_cannot_add_an_apparent_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = "ci\naffected input at fake.yml";
    fs::write(dir.path().join(path), steps(&["1.2.3"])).unwrap();
    let pins = json!([{"action":"oven-sh/setup-bun","input":"bun-version","file":"bun.txt"}]);
    let out = check_pins(&dir, &pins, &[path], "text", 2);
    let errors = String::from_utf8(out.stderr).unwrap();
    assert!(
        errors.contains(r"affected input at ci\naffected input at fake.yml:4:"),
        "{errors}"
    );
}

#[test]
fn project_errors_distinguish_files_and_tool_rows() {
    let dir = tempfile::tempdir().unwrap();
    let pins = json!([
        {"action":"a/setup","input":"one","file":".tool-versions","tool":"bun"},
        {"action":"a/setup","input":"two","file":".tool-versions","tool":"node"},
        {"action":"a/setup","input":"three","file":"other.txt","tool":"bun"},
        {"action":"a/setup","input":"four","file":"other.txt","tool":"bun"}
    ]);
    fs::write(dir.path().join("ci.yml"), "steps:\n  - uses: a/setup@v1\n    with: {one: 1.2.3, two: 1.2.3, three: 1.2.3, four: 1.2.3}\n").unwrap();
    let out = check_pins(&dir, &pins, &["ci.yml"], "text", 2);
    let errors = String::from_utf8(out.stderr).unwrap();
    for source in [
        ".tool-versions: tool bun",
        ".tool-versions: tool node",
        "other.txt: tool bun",
    ] {
        assert_eq!(errors.matches(source).count(), 1, "{errors}");
    }
    assert_eq!(errors.matches("affected input at").count(), 4, "{errors}");
}

#[test]
fn each_workflow_pin_has_its_own_location() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".tool-versions"),
        "nodejs 22\nbun 1.3.14 # CI\n",
    )
    .unwrap();
    for (values, wrong) in [
        (["1.3.14", "\"1.1.38\""], "\"1.1.38\""),
        (["'1.1.38'", "1.3.14"], "'1.1.38'"),
    ] {
        let source = steps(&values);
        fs::write(dir.path().join("ci.yml"), &source).unwrap();
        let report = workflows(&dir, &["ci.yml"], 1);
        let findings = report["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{report}");
        assert_eq!(
            findings[0]["fragments"][0]["span"]["start"],
            source.find(wrong).unwrap(),
            "{report}"
        );
        assert!(
            findings[0]["related"]
                .to_string()
                .contains(".tool-versions")
        );
    }
    let paths = ["ci.yml", "build.yaml"];
    for path in paths {
        fs::write(dir.path().join(path), steps(&["1.1.38", "1.1.38"])).unwrap();
    }
    let report = workflows(&dir, &paths, 1);
    let artifacts = report["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 2);
    for artifact in artifacts {
        let findings = artifact["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 2, "{report}");
        assert_ne!(findings[0]["fragments"], findings[1]["fragments"]);
    }
    fs::write(
        dir.path().join("ci.yml"),
        steps(&["1.3.14", "'1.3.14'", "\"1.3.14\""]),
    )
    .unwrap();
    workflows(&dir, &["ci.yml"], 0);
}

#[test]
fn exceptions_do_not_hide_an_unresolved_input_or_another_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".tool-versions"), "bun 1.3.14").unwrap();
    let yaml = r"jobs:
  test:
    steps:
      - uses: oven-sh/setup-bun@v2
        with:
          # omnicaliber-disable-next-line omnicaliber/workflow-pins: Test the previous runtime
          bun-version: 1.1.38
      - uses: oven-sh/setup-bun@v2
        with: {bun-version: 1.3.14}
      - uses: oven-sh/setup-bun@v2
        with:
          bun-version: ${{ matrix.bun }}
      - uses: oven-sh/setup-bun@v2
        with: {bun-version: '1.2.0'}
";
    let path = dir.path().join("ci.yml");
    fs::write(&path, yaml).unwrap();
    let report = workflows(&dir, &["ci.yml"], 2);
    let artifact = &report["artifacts"][0];
    assert_eq!(artifact["failures"][0]["location"]["line"], 12, "{report}");
    assert_eq!(
        artifact["findings"].as_array().unwrap().len(),
        1,
        "{report}"
    );
    assert!(
        artifact["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("1.2.0")
    );
    let one = yaml.replace("1.2.0", "1.3.14");
    fs::write(&path, &one).unwrap();
    workflows(&dir, &["ci.yml"], 2);
    let resolved = one.replace("${{ matrix.bun }}", "1.3.14");
    fs::write(&path, &resolved).unwrap();
    workflows(&dir, &["ci.yml"], 0);
    fs::write(&path, resolved.replace("1.1.38", "1.3.14")).unwrap();
    let report = workflows(&dir, &["ci.yml"], 1);
    assert_eq!(
        report["artifacts"][0]["findings"][0]["rule_id"],
        "omnicaliber/unused-suppression"
    );
}

#[test]
fn workflow_requirements_count_actions_across_files_and_check_each_step() {
    fn workflow(report: &Value) -> &Value {
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["path"] == "ci.yml")
            .unwrap()
    }
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/workflow-pins";
    let pin = json!({"action":"actions/setup-node","input":"node-version","file":".nvmrc"});
    let config = common::only(json!({"rules":{(id):{"enabled":true,"options":{"pins":[pin]}}}}));
    let path = dir.path().join("ci.yml");
    let source = "steps:\n  - uses: actions/setup-node@v4\n    with: {node-version: 24.12.0}\n";
    let check = |yaml: &str, code| {
        fs::write(&path, yaml).unwrap();
        run_config(
            &dir,
            &["other.yml", "ci.yml"],
            &config,
            &["--rule-coverage"],
            code,
        )
    };
    fs::write(
        dir.path().join("other.yml"),
        "steps: [{uses: actions/checkout@v4}]",
    )
    .unwrap();
    fs::write(dir.path().join(".nvmrc"), "24.12.0").unwrap();
    let report = check(&source.replace("setup-node", "setup-nod"), 2);
    let row = &report["rule_coverage"][id];
    assert_eq!(row["status"], "incomplete", "{report}");
    assert_eq!(row["target_selections"][0]["selected"], 0);
    assert!(report.to_string().contains("0 action steps"));
    let report = check(source, 0);
    assert_eq!(
        report["rule_coverage"][id]["target_selections"][0]["selected"],
        1
    );
    let reference = source.replace("node-version: 24.12.0", "node-version-file: .nvmrc");
    check(&reference, 0);
    check(&reference.replace(".nvmrc", ".wrong"), 1);
    let both = reference.replace(".nvmrc}", ".nvmrc, node-version: 20.0.0}");
    check(&both, 1);
    for inputs in ["", "    with: {cache: npm}\n"] {
        let mixed = format!("{source}  - uses: actions/setup-node@v4\n{inputs}");
        let report = check(&mixed, 2);
        assert_eq!(
            workflow(&report)["failures"][0]["location"]["line"],
            4,
            "{report}"
        );
        let report = check(&mixed.replace("24.12.0", "23.0.0"), 2);
        assert_eq!(
            workflow(&report)["findings"].as_array().unwrap().len(),
            1,
            "{report}"
        );
    }
    fs::remove_file(dir.path().join(".nvmrc")).unwrap();
    check(&reference, 2);
    let second = json!({"action":"oven-sh/setup-bun","input":"bun-version","file":".bun-version"});
    fs::write(&path, source).unwrap();
    fs::write(dir.path().join(".nvmrc"), "24.12.0").unwrap();
    let output = check_pins(&dir, &json!([pin, second]), &["ci.yml"], "text", 2);
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("oven-sh/setup-bun")
    );
    let mut optional = pin;
    optional["require_match"] = json!(false);
    check_pins(&dir, &json!([optional]), &["other.yml"], "json", 0);
}

#[test]
fn unrelated_steps_need_no_pin_and_ambiguous_project_versions_fail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ci.yml");
    fs::write(&path, "env: {bun-version: old}\nsteps:\n  # bun-version: old\n  - uses: other/action@v1\n    with: {bun-version: old}\n  - uses: oven-sh/setup-bun@v2\n").unwrap();
    workflows(&dir, &["ci.yml"], 2);
    fs::write(&path, steps(&["1.3.14", "1.1.38"])).unwrap();
    workflows(&dir, &["ci.yml"], 2);
    for text in [
        "bun 1.3.14\nbun 1.1.38",
        "bun 1.3.14 1.1.38",
        "bun latest",
        "nodejs 22",
    ] {
        fs::write(dir.path().join(".tool-versions"), text).unwrap();
        workflows(&dir, &["ci.yml"], 2);
    }
}

#[test]
fn yaml_only_judges_named_exceptions_for_completed_source_rules() {
    let dir = tempfile::tempdir().unwrap();
    let config = common::only(json!({"rules":{
        "omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":[{
            "action":"oven-sh/setup-bun","input":"bun-version","file":".bun-version"
        }]}},
        "omnicaliber/unused-suppression":{"enabled":true}
    }}));
    fs::write(dir.path().join(".bun-version"), "1.3.14\n").unwrap();
    let path = dir.path().join("ci.yml");
    for (rule, value, code) in [
        ("", "1.3.14", 0),
        (" omnicaliber/sync", "1.3.14", 0),
        (" omnicaliber/workflow-pins", "latest", 2),
        (" omnicaliber/workflow-pins", "1.3.14", 1),
    ] {
        let source = format!(
            "steps:\n  - uses: oven-sh/setup-bun@v2\n    with:\n      # omnicaliber-disable-next-line{rule}: Test previous release\n      bun-version: {value}\n"
        );
        fs::write(&path, source).unwrap();
        let report = run_config(&dir, &["ci.yml"], &config, &[], code);
        let findings = report["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), usize::from(code == 1), "{report}");
    }
}

#[test]
fn yaml_override_keeps_distinct_spans_and_line_scoped_exceptions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".bun-version"), "1.3.14").unwrap();
    let config = common::only(json!({"rules":{
        "omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":[{
            "action":"oven-sh/setup-bun","input":"bun-version","file":".bun-version"
        }]}},
        "omnicaliber/unused-suppression":{"enabled":true}
    }}));
    let step = "{uses: oven-sh/setup-bun@v2, with: {bun-version: 1.1.38}}";
    let source = format!("steps: [{step}, {step}]\n");
    let path = dir.path().join("ci.txt");
    let check_yaml = |code| run_config(&dir, &["ci.txt"], &config, &["--format", "yaml"], code);
    fs::write(&path, &source).unwrap();
    let report = check_yaml(1);
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2, "{report}");
    assert_ne!(findings[0]["fragments"], findings[1]["fragments"]);
    fs::write(&path, format!("# omnicaliber-disable-next-line omnicaliber/workflow-pins: Both jobs target the older runtime\n{source}")).unwrap();
    check_yaml(0);
}

#[test]
fn workflow_literals_may_narrow_the_project_line() {
    let dir = tempfile::tempdir().unwrap();
    let pin = json!([{"action":"actions/setup-node","input":"node-version","file":".nvmrc"}]);
    for (project, actual, code) in [
        ("24", "24", 0),
        ("24", "24.12.0", 0),
        ("24.12.0", "24", 1),
        ("24.12", "24.13.0", 1),
        ("24.12", "24.12.0", 0),
        ("24", "'25'", 1),
        ("24", "'240'", 1),
        ("24.12.0", "24.12.1", 1),
        ("24", "24.10", 2),
        ("24", "'024'", 2),
        ("24", "'24.x'", 2),
        ("24", "latest", 2),
        ("24", "'24.1.2.3'", 2),
    ] {
        fs::write(dir.path().join(".nvmrc"), project).unwrap();
        fs::write(
            dir.path().join("ci.yml"),
            format!("steps: [{{uses: actions/setup-node@v4, with: {{node-version: {actual}}}}}]"),
        )
        .unwrap();
        check_pins(&dir, &pin, &["ci.yml"], "json", code);
    }
}

#[test]
fn setup_actions_can_require_the_shared_file() {
    let dir = tempfile::tempdir().unwrap();
    for (runtime, file, version) in [
        ("node", ".nvmrc", "24"),
        ("python", ".python-version", "3.14"),
    ] {
        let action = format!("actions/setup-{runtime}");
        let literal = format!("{runtime}-version");
        let reference = format!("{literal}-file");
        fs::write(dir.path().join(file), version).unwrap();
        for (input, fields, code) in [
            (&literal, format!("{reference}: {file}"), 0),
            (
                &literal,
                format!("{literal}: '{version}', {reference}: {file}"),
                0,
            ),
            (&literal, format!("{literal}: '20', {reference}: {file}"), 1),
            (&reference, format!("{reference}: {file}"), 0),
            (&reference, format!("{reference}: .other"), 1),
            (&reference, format!("{literal}: '{version}'"), 1),
            (
                &reference,
                format!("{literal}: '{version}', {reference}: {file}"),
                1,
            ),
            (
                &reference,
                format!("{reference}: '${{{{ inputs.file }}}}'"),
                2,
            ),
            (
                &reference,
                format!("{reference}: {file}, {}: {file}", reference.to_uppercase()),
                2,
            ),
            (&reference, "cache: npm".to_owned(), 2),
        ] {
            let pins = json!([{"action":action,"input":input,"file":file}]);
            fs::write(
                dir.path().join("ci.yml"),
                format!("steps: [{{uses: {action}@v6, with: {{{fields}}}}}]"),
            )
            .unwrap();
            let out = check_pins(&dir, &pins, &["ci.yml"], "json", code);
            if code == 1 && input == &reference {
                assert!(
                    String::from_utf8(out.stdout)
                        .unwrap()
                        .contains(&format!("Use only {reference}: {file}"))
                );
            }
        }
    }
}

#[test]
fn python_precision_and_independent_jobs_survive_incomplete_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/workflow-pins";
    let config = common::only(json!({"rules":{(id):{"enabled":true,"options":{"pins":[{
        "action":"actions/setup-python","input":"python-version","file":".python-version"
    }]}}}}));
    fs::write(dir.path().join(".python-version"), "3.10").unwrap();
    fs::write(
        dir.path().join("ci.yml"),
        r"jobs:
  ok:
    steps: [{uses: actions/setup-python@v6, with: {python-version: '3.10'}}]
  drift:
    steps: [{uses: actions/setup-python@v6, with: {python-version: '3.1'}}]
  ambiguous:
    steps: [{uses: actions/setup-python@v6, with: {python-version: 3.10}}]
",
    )
    .unwrap();
    let report = run_config(&dir, &["ci.yml"], &config, &["--rule-coverage"], 2);
    assert_eq!(
        report["rule_coverage"][id]["target_selections"][0]["selected"],
        3
    );
    let file = &report["artifacts"][0];
    assert_eq!(file["findings"].as_array().unwrap().len(), 1);
    assert!(
        file["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Use '3.10'")
    );
    assert_eq!(file["failures"][0]["location"]["line"], 7);
}

#[test]
fn a_file_expression_cannot_match_a_literal_checkout_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = "${{ inputs.file }}";
    fs::write(dir.path().join(path), "24").unwrap();
    fs::write(
        dir.path().join("ci.yml"),
        format!("steps: [{{uses: actions/setup-node@v6, with: {{node-version-file: '{path}'}}}}]"),
    )
    .unwrap();
    let pins = json!([{"action":"actions/setup-node","input":"node-version-file","file":path}]);
    let out = check_pins(&dir, &pins, &["ci.yml"], "json", 2);
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("needs a literal path")
    );
}

#[test]
fn custom_actions_require_identical_numeric_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let pins = json!([{"action":"example/setup","input":"version","file":"runtime.txt"}]);
    for (project, actual, code) in [
        ("2026", "2026", 0),
        ("2026", "2026.4", 1),
        ("2026.4", "2026.4", 0),
        ("2026.04", "2026.04", 2),
        ("2026", "2026-04", 2),
    ] {
        fs::write(dir.path().join("runtime.txt"), project).unwrap();
        fs::write(
            dir.path().join("ci.yml"),
            format!("steps: [{{uses: example/setup@v1, with: {{version: '{actual}'}}}}]"),
        )
        .unwrap();
        check_pins(&dir, &pins, &["ci.yml"], "json", code);
    }
}
