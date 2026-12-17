//! One configuration through every host: the acceptance test of ADR 0065.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod hosts;

use hosts::{Client, Server, stream};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
    time::Duration,
};

const ACTIONS: &str = "project/one-action-version";
const DASH: &str = "omnicaliber/no-em-dash";
const REFERENCES: &str = "omnicaliber/references-exist";
const TERMS: &str = "omnicaliber/preferred-terms";
/// Each rule that has rule tests here, with the text of each of its findings.
const RULES: [(&str, &str); 4] = [
    (ACTIONS, "actions/checkout@v4"),
    (DASH, "—"),
    (REFERENCES, ".md"),
    (TERMS, "utilize"),
];

/// Path, rule, message, line, and column.
type Found = (String, String, String, u64, u64);

/// The rules that the language server leaves out and names in a warning, because it
/// checks one buffer. It has two other documented differences: an error for a file that no
/// format reads, and one for a malformed file whose rules are all skipped, because it
/// doesn't show the skips.
const NOT_IN_AN_EDITOR: [(&str, &str); 2] = [
    (ACTIONS, "compares several files"),
    (REFERENCES, "needs project files"),
];

/// What a host said about some paths.
#[derive(Debug, Default, PartialEq)]
struct Said {
    /// In order, because hosts may order files differently. Repeats count.
    findings: Vec<Found>,
    failures: BTreeSet<String>,
    /// Path, rule, and reason. The path is empty for a skip of the whole run.
    skipped: BTreeSet<(String, String, String)>,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

impl Said {
    /// Read the JSON report of the command line and watch mode.
    fn in_report(report: &Value) -> Self {
        let mut said = Self::default();
        for artifact in list(&report["artifacts"]) {
            let path = text(&artifact["path"]);
            for finding in list(&artifact["findings"]) {
                let (rule, message) = (text(&finding["rule_id"]), text(&finding["message"]));
                let at = &finding["fragments"][0];
                let (line, column) = (at["line"].as_u64(), at["column"].as_u64());
                let found = (path.clone(), rule, message, line.unwrap(), column.unwrap());
                said.findings.push(found);
            }
            for failure in list(&artifact["failures"]) {
                let (stage, message) = (text(&failure["extension"]), text(&failure["message"]));
                said.failures.insert(format!("{path}: {stage}: {message}"));
            }
            for skip in list(&artifact["skipped"]) {
                let (rule, reason) = (text(&skip["rule"]), text(&skip["reason"]));
                said.skipped.insert((path.clone(), rule, reason));
            }
        }
        for record in list(&report["file_sets"]) {
            for failure in list(&record["failures"]) {
                let failure = format!("{}: {}", text(&record["rule"]), text(failure));
                said.failures.insert(failure);
            }
        }
        said.findings.sort();
        said
    }

    /// Read the result of an MCP tool.
    fn in_result(result: &Value) -> Self {
        let mut said = Self::default();
        for finding in list(&result["findings"]) {
            said.findings.push((
                text(&finding["path"]),
                text(&finding["rule"]),
                text(&finding["message"]),
                finding["line"].as_u64().unwrap(),
                finding["column"].as_u64().unwrap(),
            ));
        }
        said.findings.sort();
        said.failures = list(&result["errors"]).map(text).collect();
        for group in list(&result["skipped"]) {
            let mut paths: Vec<_> = list(&group["paths"]).map(text).collect();
            if paths.is_empty() {
                paths.push(String::new());
            }
            for path in paths {
                for rule in list(&group["rules"]) {
                    let skip = (path.clone(), text(rule), text(&group["reason"]));
                    said.skipped.insert(skip);
                }
            }
        }
        said
    }
}

fn workflow(version: &str) -> String {
    format!("on: push\njobs:\n  build:\n    steps:\n      - uses: actions/checkout@{version}\n")
}

fn project() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let manifest = hosts::source_actions();
    let config = json!({
        "project": "references.json",
        "plugins": [{"manifest": "project.json", "version": "1.0.0"}],
        "rules": {
            ACTIONS: {"sets": {"workflows": {"files": ["ci/*", "only/*"]}}},
            DASH: {},
            REFERENCES: {},
            TERMS: {"options": {"terms": {"utilize": "use"}}},
        },
        "overrides": [{"files": ["ci/off.yml"], "rules": {ACTIONS: {"enabled": false}}}],
    });
    let references = json!({"projects": [
        {"name": "docs", "root": "docs", "revision": "test", "heading_anchors": "gfm"}
    ]});
    for (path, text) in [
        ("project.json", manifest.to_string()),
        ("omnicaliber.json", config.to_string()),
        ("references.json", references.to_string()),
        ("ci/a.yml", workflow("v5")),
        ("ci/b.yml", workflow("v5")),
        // No format reads this one, and it has the finding.
        ("ci/d.unknown", workflow("v4")),
        // The override hides the finding here.
        ("ci/off.yml", workflow("v4")),
        ("only/e.unknown", workflow("v5")),
        ("docs/dash.md", "One — two. See [it](gone.md).\n".into()),
        // Every rule skips this one.
        ("docs/broken.json", "{".into()),
        ("docs/broken.mdx", "{".into()),
        ("docs/guide.md", "# How to utilize it\n".into()),
        (
            "docs/index.md",
            "[old](guide.md#how-to-utilize-it) and [new](guide.md#how-to-use-it)\n".into(),
        ),
    ] {
        let path = directory.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    directory
}

fn omnicaliber(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command.current_dir(root).args(args);
    command
}

fn command_line(root: &Path, args: &[&str]) -> Said {
    let args = [&["check", "--output-format", "json"], args].concat();
    let output = omnicaliber(root, &args).output().unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    let report = serde_json::from_slice(&output.stdout);
    Said::in_report(&report.unwrap_or_else(|_| panic!("{args:?}: {error}")))
}

fn watch(root: &Path, paths: &[&str]) -> Said {
    let args = [&["check", "--watch", "--output-format", "json"], paths].concat();
    let (_running, reports) = stream(omnicaliber(root, &args));
    Said::in_report(&reports.recv_timeout(Duration::from_secs(60)).unwrap())
}

/// Check that a rule test for each rule, with the file's own text, agrees with `said`.
fn rule_tests(root: &Path, path: &str, said: &Said) {
    let content = fs::read_to_string(root.join(path)).unwrap();
    // A suite runs one rule, and only the file-set rule can read a file without a format.
    let readable = |(rule, _): &(&str, &str)| *rule == ACTIONS || !path.ends_with(".unknown");
    for (rule, evidence) in RULES.into_iter().filter(readable) {
        let expect: Vec<_> = said
            .findings
            .iter()
            .filter(|found| found.1 == rule)
            .map(|_| json!({"finding": rule, "substring": evidence}))
            .collect();
        // A case fails when its rule didn't run or the file can't be read.
        let skipped = said.skipped.iter().find(|(_, skipped, _)| skipped == rule);
        let reason = skipped
            .map(|(_, _, reason)| reason.clone())
            .or_else(|| Some(said.failures.first()?.rsplit_once(": ")?.1.to_owned()));
        let suite = json!({"config": "omnicaliber.json", "cases": [
            {"rule": rule, "name": path, "path": path, "text": content, "expect": expect},
            // Every suite needs a silent case. Its result doesn't matter here.
            {"rule": rule, "name": "silent", "format": "md", "text": "", "expect": []},
        ]});
        fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        let output = omnicaliber(root, &["plugin", "test-suite", "cases.json"])
            .output()
            .unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        let status = if reason.is_some() { "FAIL" } else { "ok" };
        let line = format!("{status} {rule} :: {path}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(printed.contains(&line), "{line}: {printed}{error}");
        let reason = reason.unwrap_or_default();
        assert!(printed.contains(&reason), "{path}: {reason}: {printed}");
    }
}

/// Check that the editor shows what `said` has for this file, apart from its
/// documented differences.
fn language_server(root: &Path, path: &str, said: &Said) {
    let root = root.canonicalize().unwrap();
    let folder = root.to_str().unwrap();
    let mut client = Client::launch(&root, &["--allow-config-commands", folder], &root);
    client.open(path, &fs::read_to_string(root.join(path)).unwrap());
    let shown: Vec<_> = client
        .diagnostics(path)
        .iter()
        .map(|item| {
            let rule = item["code"].as_str().unwrap_or_default().to_owned();
            (rule, text(&item["message"]))
        })
        .collect();
    if path.ends_with(".unknown") {
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert!(shown[0].1.contains("unknown file extension"), "{shown:?}");
        return;
    }
    if path == "docs/broken.json" {
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert!(shown[0].1.contains("EOF while parsing"), "{shown:?}");
        return;
    }
    let left_out = |rule: &str| NOT_IN_AN_EDITOR.iter().any(|(left, _)| *left == rule);
    let found: Vec<_> = said
        .findings
        .iter()
        .filter(|found| found.0 == path && !left_out(&found.1))
        .map(|found| (found.1.clone(), found.2.clone()))
        .collect();
    let (failed, shown): (Vec<_>, Vec<_>) =
        shown.into_iter().partition(|(rule, _)| rule.is_empty());
    assert_eq!(shown, found, "{path}");
    let failures: Vec<_> = said
        .failures
        .iter()
        .filter(|failure| {
            !NOT_IN_AN_EDITOR
                .iter()
                .any(|(rule, _)| failure.contains(rule))
        })
        .collect();
    assert_eq!(failed.len(), failures.len(), "{path}: {failed:?}");
    for ((_, message), failure) in failed.iter().zip(failures) {
        let reason = failure.rsplit_once(": ").unwrap().1;
        assert!(message.contains(reason), "{message}: {failure}");
    }
    let warnings = client.warnings.join("\n");
    for (rule, reason) in NOT_IN_AN_EDITOR {
        // The server doesn't list a set's files, so it names the rule for any file where
        // the rule is on.
        let applies = if rule == ACTIONS {
            path != "ci/off.yml"
        } else {
            !said.skipped.iter().any(|(_, skipped, _)| skipped == rule)
        };
        let named = warnings.contains(&format!("{rule} ({reason})"));
        assert_eq!(named, applies, "{path}: {rule}: {warnings}");
    }
    client.shut_down();
}

#[test]
fn every_host_says_the_same_about_one_configuration() {
    let directory = project();
    let root = directory.path();
    let mut server = Server::start(root);
    let mut counts = BTreeMap::new();
    for paths in [
        &["ci/a.yml"][..],
        &["ci/d.unknown"],
        &["ci/off.yml"],
        &["docs/dash.md"],
        &["docs/broken.json"],
        &["docs/broken.mdx"],
        &["docs/index.md"],
        // Its only file is a member that no format reads.
        &["only"],
        &["docs/dash.md", "docs/broken.mdx", "ci/off.yml"],
    ] {
        let said = command_line(root, paths);
        assert_eq!(watch(root, paths), said, "{paths:?}");
        // MCP takes files, and not directories.
        if paths != ["only"] {
            let result = server.call("lint", &json!({"paths": paths}));
            assert_eq!(Said::in_result(&result), said, "{paths:?}");
        }
        if let [path] = paths
            && root.join(path).is_file()
        {
            rule_tests(root, path, &said);
            language_server(root, path, &said);
        }
        if paths == ["ci/off.yml"] || paths == ["docs/broken.json"] {
            assert!(said.skipped.contains(&(
                paths[0].to_owned(),
                "omnicaliber/front-matter-truncated-value".to_owned(),
                "does not support structured input".to_owned(),
            )));
        }
        counts.insert(
            paths.join(" "),
            [said.findings.len(), said.failures.len(), said.skipped.len()],
        );
    }
    // The hosts must agree on something other than silence.
    assert_eq!(counts["ci/d.unknown"], [1, 0, 0]);
    assert_eq!(counts["only"], [1, 0, 0]);
    assert_eq!(counts["ci/off.yml"], [1, 0, 5]);
    assert_eq!(counts["docs/dash.md"], [2, 0, 1]);
    assert_eq!(counts["docs/broken.json"], [0, 0, 6]);
    assert_eq!(counts["docs/broken.mdx"][1], 1);
}

/// A member that the rule can't read withholds its findings in every host.
#[test]
fn every_host_reports_a_file_set_rule_that_fails() {
    let directory = project();
    let root = directory.path();
    let broken = workflow("v5").replace("actions/checkout@v5", "broken");
    fs::write(root.join("ci/b.yml"), broken).unwrap();
    let mut server = Server::start(root);
    let said = command_line(root, &["ci/a.yml"]);
    assert_eq!(said.failures.len(), 1, "{said:?}");
    assert!(
        said.failures
            .first()
            .unwrap()
            .contains("'broken' has no version")
    );
    assert_eq!(watch(root, &["ci/a.yml"]), said);
    let result = server.call("lint", &json!({"paths": ["ci/a.yml"]}));
    assert_eq!(Said::in_result(&result), said);
    let suite = json!({"config": "omnicaliber.json", "cases": [
        {"rule": ACTIONS, "name": "a", "path": "ci/a.yml", "text": workflow("v5"), "expect": []}
    ]});
    fs::write(root.join("cases.json"), suite.to_string()).unwrap();
    let tests = omnicaliber(root, &["plugin", "test-suite", "cases.json"])
        .output()
        .unwrap();
    let printed = String::from_utf8(tests.stdout).unwrap();
    assert!(
        printed.contains(&format!("FAIL {ACTIONS} :: a")),
        "{printed}"
    );
    assert!(printed.contains("'broken' has no version"), "{printed}");
}

/// The command line and MCP fix files. The others check what the command line wrote.
#[test]
fn every_host_reports_a_link_to_a_heading_that_a_fix_renames() {
    for paths in [
        ["docs/guide.md", "docs/index.md"],
        ["docs/index.md", "docs/guide.md"],
    ] {
        let directory = project();
        let root = directory.path();
        let mut server = Server::start(root);
        let arguments = json!({"paths": paths, "unsafe_fixes": true});
        let proposed = Said::in_result(&server.call("fix", &arguments));
        let found: Vec<_> = proposed.findings.iter().collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].2.contains("how-to-utilize-it"), "{found:?}");

        // `--fix` prints text only.
        let fix = ["check", "--fix", "--unsafe-fixes", paths[0], paths[1]];
        let output = omnicaliber(root, &fix).output().unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        assert_eq!(printed.matches(REFERENCES).count(), 1, "{printed}");
        assert!(printed.contains(&found[0].2), "{printed}");
        assert_eq!(command_line(root, &paths), proposed);
        assert_eq!(watch(root, &paths), proposed);
        let checked = server.call("lint", &json!({"paths": paths}));
        assert_eq!(Said::in_result(&checked), proposed);
        rule_tests(
            root,
            "docs/index.md",
            &command_line(root, &["docs/index.md"]),
        );
    }
}
