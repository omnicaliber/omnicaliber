//! Rules that compare files: the acceptance cases of ADR 0064 on each host.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;
mod hosts;

use hosts::{Server, stream};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const ACTIONS: &str = "project/one-action-version";
const MISMATCH: &str = "actions/checkout is at v4 here and at v5 elsewhere";

struct Project(tempfile::TempDir);

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn report(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|_| panic!("{}\n{}", self.stdout, self.stderr))
    }

    /// Each finding as `path: message`.
    fn findings(&self) -> Vec<String> {
        findings(&self.report())
    }

    /// The failures of the first file-set record.
    fn failures(&self) -> Vec<String> {
        let record = &self.report()["file_sets"][0];
        let failures = record["failures"].as_array();
        failures
            .into_iter()
            .flatten()
            .map(|failure| failure.as_str().unwrap().to_owned())
            .collect()
    }
}

fn findings(report: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for artifact in report["artifacts"].as_array().unwrap() {
        for finding in artifact["findings"].as_array().unwrap() {
            if finding["accepted"] != true {
                found.push(format!(
                    "{}: {}",
                    artifact["path"].as_str().unwrap(),
                    finding["message"].as_str().unwrap()
                ));
            }
        }
    }
    found
}

fn workflow(uses: &str) -> String {
    format!("on: push\njobs:\n  build:\n    steps:\n      - uses: {uses}\n")
}

impl Project {
    /// A project with the rules of `examples/file-sets`, and workflows `a`, `b`, and
    /// `c`, of which only `c` has an old version.
    fn example() -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/file-sets");
        let manifest = fs::read_to_string(example.join("project.json")).unwrap();
        let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
        // The script finds the SDK from its own path.
        manifest["command"][1] = json!(example.join("rules.py").canonicalize().unwrap());
        project.write("project.json", manifest.to_string());
        project.configure(&json!({ACTIONS: {
            "sets": {"workflows": {"files": ["ci/*.yml"]}}
        }}));
        project.write("ci/a.yml", workflow("actions/checkout@v5"));
        project.write("ci/b.yml", workflow("actions/checkout@v5"));
        project.write("ci/c.yml", workflow("actions/checkout@v4"));
        project
    }

    /// A project with one rule, `project/check`, over the set `all`.
    fn with_worker(requires: &[&str], files: &[&str], body: &str) -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        project.write(
            "project.json",
            json!({
                "protocol": 2, "id": "project", "version": "1.0.0",
                "command": ["python3", "./worker.py"],
                "rules": {"check": {
                    "sets": {"all": {"requires": requires}},
                    "options_schema": {"type": "object"},
                }},
            })
            .to_string(),
        );
        project.write("worker.py", common::worker("project", body));
        project.configure(&json!({"project/check": {"sets": {"all": {"files": files}}}}));
        project
    }

    fn configure(&self, rules: &Value) {
        self.configure_all(&json!({"rules": rules}));
    }

    fn configure_all(&self, config: &Value) {
        let mut config = config.clone();
        config["plugins"] = json!([{"manifest": "project.json", "version": "1.0.0"}]);
        self.write("omnicaliber.json", common::only(config).to_string());
    }

    fn flags(&self) {
        self.configure(&json!({"project/flag-has-entry": {"sets": {
            "usages": {"files": ["src/*.ts"]},
            "registry": {"files": ["flags.json"]},
        }}}));
        self.write("src/a.ts", "isEnabled('known'); isEnabled('unknown');\n");
        self.write("src/b.ts", "isEnabled('known');\n");
        self.write("flags.json", "{\"known\": true}");
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        self.cli(&[&["check"][..], args].concat())
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.current_dir(self.0.path()).args(args);
        command
    }

    fn invoke_with_timeout(&self, args: &[&str]) -> Run {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut command = tokio::process::Command::from(self.cli(args));
        let output = runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), command.kill_on_drop(true).output())
                .await
                .expect("CLI timed out")
                .unwrap()
        });
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn invoke(&self, args: &[&str]) -> Run {
        finish(self.cli(args))
    }

    fn run(&self, args: &[&str]) -> Run {
        finish(self.command(args))
    }

    fn json(&self, args: &[&str]) -> Run {
        self.run(&[&["--output-format", "json"], args].concat())
    }
}

fn finish(mut command: Command) -> Run {
    let output = command.output().unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn every_input_that_reaches_a_member_gives_the_same_finding() {
    let project = Project::example();
    let expected = [format!("ci/c.yml: {MISMATCH}")];
    let inputs: [&[&str]; 7] = [
        &["ci/a.yml"],
        &["ci/c.yml"],
        &["ci"],
        &["."],
        &["ci/*.yml"],
        &["ci/c.yml", "ci/a.yml"],
        &["--jobs", "1", "ci/a.yml", "ci/b.yml", "ci/c.yml"],
    ];
    let mut records = Vec::new();
    for input in inputs {
        let run = project.json(input);
        assert_eq!(run.code, Some(1), "{input:?}: {}", run.stderr);
        assert_eq!(run.findings(), expected, "{input:?}");
        let report = run.report();
        let finding = report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|artifact| artifact["findings"].as_array().unwrap())
            .next()
            .unwrap()
            .clone();
        assert_eq!(finding["fragments"][0]["line"], 5);
        assert_eq!(finding["fragments"][1]["path"], "ci/a.yml");
        records.push((finding, report["file_sets"].clone()));
    }
    for record in &records {
        assert_eq!(record, &records[0]);
    }
    let set = &records[0].1[0]["sets"]["workflows"];
    assert_eq!(set["files"], json!(["ci/*.yml"]));
    assert_eq!(set["complete"], true);
    let paths: Vec<_> = set["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["ci/a.yml", "ci/b.yml", "ci/c.yml"]);
    assert!(set["members"][0]["snapshot"].is_object(), "{set}");

    let mut command = project.command(&["--config", "../omnicaliber.json", "a.yml"]);
    command.current_dir(project.0.path().join("ci"));
    let nested = finish(command);
    assert!(
        nested.stdout.contains("c.yml:5:15: error"),
        "{}",
        nested.stdout
    );
}

#[test]
fn a_file_that_fails_withholds_what_it_could_change() {
    let project = Project::example();
    project.write("ci/d.yml", b"\xff\xfe");
    let run = project.json(&["ci/a.yml"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(run.findings(), [""; 0]);
    let failure = run.failures().join("\n");
    assert!(
        failure.contains("set workflows is incomplete: ci/d.yml"),
        "{failure}"
    );
    assert!(failure.contains("UTF-8"), "{failure}");
    assert!(failure.contains("1 finding withheld"), "{failure}");
    assert!(
        run.stderr.contains(&format!("{ACTIONS}: {failure}")),
        "{}",
        run.stderr
    );

    project.write("ci/d.yml", workflow("broken"));
    project.write("ci/e.yml", workflow("broken"));
    let failure = project.json(&["ci/a.yml"]).failures().join("\n");
    assert!(failure.contains("'broken' has no version"), "{failure}");
    assert!(failure.contains("(1 other file failed)"), "{failure}");
}

#[test]
fn a_finding_holds_when_the_sets_that_it_needs_are_complete() {
    let project = Project::example();
    project.flags();
    let unknown = "src/a.ts: flag 'unknown' isn't in the registry";
    assert_eq!(project.json(&["flags.json"]).findings(), [unknown]);

    project.write("src/b.ts", b"\xff");
    let usages = project.json(&["src/a.ts"]);
    assert_eq!(usages.code, Some(2), "{}", usages.stderr);
    assert_eq!(usages.findings(), [unknown]);

    project.flags();
    project.write("flags.json", "{");
    let registry = project.json(&["src/a.ts"]);
    assert_eq!(registry.code, Some(2), "{}", registry.stderr);
    assert_eq!(registry.findings(), [""; 0]);
    let failure = registry.failures().join("\n");
    assert!(failure.contains("EOF while parsing"), "{failure}");
    assert!(failure.contains("3 findings withheld"), "{failure}");
}

#[test]
fn a_file_that_cannot_supply_the_input_makes_the_set_incomplete() {
    let project = Project::example();
    project.configure(&json!({ACTIONS: {
        "sets": {"workflows": {"files": ["ci/*"]}}
    }}));
    project.write("ci/guide.pdf", "%PDF-1.7");
    let run = project.json(&["ci/a.yml"]);
    assert_eq!(run.code, Some(2));
    let failure = run.failures().join("\n");
    assert!(
        failure.contains("ci/guide.pdf: needs a YAML or JSON file"),
        "{failure}"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_directory_makes_the_set_incomplete_unless_it_is_excluded() {
    let project = Project::example();
    let files = json!({"files": ["ci/**/*.yml"]});
    project.configure(&json!({ACTIONS: {"sets": {"workflows": files}}}));
    project.write("shared/d.yml", workflow("actions/checkout@v4"));
    std::os::unix::fs::symlink("../shared", project.0.path().join("ci/shared")).unwrap();
    let run = project.json(&["ci/a.yml"]);
    assert_eq!(run.code, Some(2));
    let failure = run.failures().join("\n");
    assert!(failure.contains("ci/shared"), "{failure}");
    for input in ["ci/shared", "ci/shared/d.yml", "ci/shared/*.yml"] {
        assert_eq!(project.json(&[input]).code, Some(2), "{input}");
    }

    let files = json!({"files": ["ci/**/*.yml"], "exclude": ["ci/shared"]});
    project.configure(&json!({ACTIONS: {"sets": {"workflows": files}}}));
    assert_eq!(project.json(&["ci/a.yml"]).code, Some(1));
}

/// Reports each message in `messages.txt` about the whole first file, and how many
/// facts there were.
const MESSAGES: &str = "
if r['operation'] == 'collect':
    result = {'facts': []}
else:
    files = r['sets']['all']['files']
    at = {'kind': 'file', 'path': files[0]['path']}
    lines = pathlib.Path('messages.txt').read_text().splitlines()
    result = {'targets_examined': len(files), 'findings': [{'message': line, 'primary': at} for line in lines]}
";

#[test]
fn set_findings_distinguish_codes_and_keep_valid_siblings() {
    let worker = MESSAGES.replace("'message': line", "'message': 'problem', 'code': line");
    let project = Project::with_worker(&["source"], &["*.md"], &worker);
    project.write("a.md", "One.\n");
    project.write("messages.txt", "first\nfirst\ninvalid code\nsecond");
    let run = project.json(&["a.md"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(run.failures().join("").contains("invalid finding code"));
    let report = run.report();
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0]["finding_code"], "first");
    assert_eq!(findings[1]["finding_code"], "second");
}

#[test]
fn a_set_without_facts_is_still_compared() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    project.write("a.md", "One.\n");
    project.write("b.md", "Two.\n");
    project.write("messages.txt", "nothing here");
    let run = project.json(&["--rule-coverage", "b.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.findings(), ["a.md: nothing here"]);
    let record = &run.report()["file_sets"][0];
    assert_eq!(record["worker_targets"], 2);
    let rule = record["rule"].as_str().unwrap();
    assert_eq!(
        run.report()["rule_coverage"][rule]["worker_targets"]["examined"],
        2
    );
}

fn python_file_set_project() -> Project {
    let project = Project(tempfile::tempdir().unwrap());
    let definition = json!({
        "sets": {"all": {"requires": ["source"]}},
        "options_schema": {"type": "object"},
    });
    project.write(
        "project.json",
        json!({
            "protocol": 2, "id": "project", "version": "1.0.0",
            "command": ["python3", "./worker.py"],
            "rules": {"check": definition, "second": definition},
        })
        .to_string(),
    );
    let rule = json!({"sets": {"all": {"files": ["*.md"]}}});
    project.configure(&json!({
        "project/check": rule, "project/second": rule,
        "omnicaliber/no-em-dash": {"severity": "error"}
    }));
    project.write("a.md", "text");
    project
}

fn assert_sdk_versions(run: &impl Fn(&str, &str, &str) -> Run) {
    for (setup, version) in [
        ("", "unknown"),
        (
            "sdk._sdk_version = lambda: ' [Python SDK 0.15.0]'",
            "0.15.0",
        ),
    ] {
        let result = run(
            &format!(
                "import omnicaliber_worker.file_sets as sdk\n{setup}\ndel sdk.Member.declarations"
            ),
            "return member.declarations",
            "return []",
        );
        assert_eq!(result.code, Some(2), "{}", result.stderr);
        assert_eq!(result.stderr.matches("Member.declarations").count(), 1);
        assert!(
            result.stderr.contains(&format!("Worker version {version}")),
            "{}",
            result.stderr
        );
    }
}

#[test]
fn missing_python_file_set_apis_get_one_hint() {
    let project = python_file_set_project();
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../python");
    let run = |setup: &str, collect: &str, check: &str| {
        project.write("worker.py", format!(r#"
import sys
sys.path.insert(0, {sdk:?})
from omnicaliber_worker import Worker, FileSetRule
{setup}
def collect(member, options):
    {collect}

def compare(sets, options):
    {check}

Worker("project", "1.0.0", {{name: FileSetRule(collect, compare) for name in ["check", "second"]}}).serve()
"#));
        project.invoke_with_timeout(&["check", "--output-format", "json", "a.md"])
    };
    let call = "sets.declare_dependencies({})";
    let old = "from omnicaliber_worker.document import _Dependencies\ndel _Dependencies.declare_dependencies";
    for (setup, check) in [("", call), (old, "return sets['all'].facts")] {
        let result = run(setup, "return []", check);
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        assert!(!result.stderr.contains("omnicaliber-worker"));
    }
    let unrelated = run("", "return []", "sets.typographical_error()");
    assert_eq!(unrelated.code, Some(2), "{}", unrelated.stderr);
    assert!(unrelated.stderr.contains("AttributeError"));
    assert!(!unrelated.stderr.contains("omnicaliber-worker"));

    let member = run(old, "member.declare_dependencies({})", "return []");
    assert_eq!(member.code, Some(2), "{}", member.stderr);
    assert!(
        member.stderr.contains("Member.declare_dependencies"),
        "{}",
        member.stderr
    );

    let declaration = run(
        "from omnicaliber_worker import Member\ndel Member.declaration_fact",
        "member.declaration_fact(None, None)",
        "return []",
    );
    assert_eq!(declaration.code, Some(2), "{}", declaration.stderr);
    assert!(declaration.stderr.contains("Member.declaration_fact"));
    assert!(declaration.stderr.contains("Worker version unknown"));

    assert_sdk_versions(&run);

    let subjects = run(
        "from omnicaliber_worker import CollectedSets\ndel CollectedSets.report_subjects",
        "return []",
        "sets.report_subjects([])",
    );
    assert_eq!(subjects.code, Some(2), "{}", subjects.stderr);
    assert!(subjects.stderr.contains("CollectedSets.report_subjects"));

    project.write("a.md", "Old \u{2014} text.");
    let result = run(old, "return []", call);
    assert_eq!(result.code, Some(2), "{}", result.stderr);
    assert_eq!(result.report()["completion"], "partial");
    assert_eq!(result.findings().len(), 1);
    for rule in ["project/check", "project/second"] {
        let error =
            "AttributeError: 'CollectedSets' object has no attribute 'declare_dependencies'";
        assert!(
            result.stderr.contains(&format!("{rule}: {error}")),
            "{}",
            result.stderr
        );
    }
    assert_eq!(result.stderr.matches("omnicaliber-worker").count(), 1);
    assert!(result.stderr.contains("CollectedSets.declare_dependencies"));
    assert!(result.stderr.contains(env!("CARGO_PKG_VERSION")));
    assert!(result.stderr.contains("uv lock --script"));

    project.write(
        "cases.json",
        json!({
            "config": "omnicaliber.json",
            "cases": [{
                "name": "fixture", "path": "a.md", "text": "text",
                "expect": [{"rule": "omnicaliber/no-em-dash", "lines": []}]
            }]
        })
        .to_string(),
    );
    let suite = project.invoke_with_timeout(&["test", "cases.json"]);
    assert_eq!(suite.code, Some(2), "{}", suite.stderr);
    assert_eq!(
        suite.stderr.matches("omnicaliber-worker").count(),
        1,
        "{}",
        suite.stderr
    );
}

#[test]
fn an_incomplete_set_preserves_independent_baseline_matches() {
    let worker = "
if r['operation'] == 'collect':
    result = {'facts': [], 'errors': ['missing slug'] if 'broken' in r['source'] else []}
else:
    result = {'findings': []}
";
    let project = Project::with_worker(&["source"], &["*.md"], worker);
    project.configure(&json!({
        "project/check": {"sets": {"all": {"files": ["*.md"]}}},
        "omnicaliber/no-em-dash": {"severity": "error"},
    }));
    project.write("a.md", "Old \u{2014} text.\n");
    project.write("independent.txt", "Old \u{2014} text.\n");
    let written = project.run(&[
        "--write-baseline",
        "baseline.json",
        "a.md",
        "independent.txt",
    ]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);

    project.write("a.md", "Old \u{2014} text.\nNew \u{2014} broken.\n");
    project.write("independent.txt", "Fixed.\n");
    let run = project.json(&["--baseline", "baseline.json", "a.md", "independent.txt"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.failures()
            .join(" ")
            .contains("set all is incomplete: a.md"),
        "{}",
        run.stdout
    );
    let report = run.report();
    assert_eq!(report["baseline_usage"][0]["path"], "independent.txt");
    assert_eq!(report["baseline_usage"][0]["state"], "unused");
    let artifact = &report["artifacts"][0];
    let found = artifact["findings"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["fragments"][0]["line"], 2);
    assert_eq!(artifact["comparison"]["matches"][0]["accepted"], true);
    project.write("a.md", "Fixed broken.\n");
    let partial = project.json(&["--baseline", "baseline.json", "a.md"]);
    assert_eq!(partial.code, Some(2));
    let report = partial.report();
    assert_eq!(report["baseline_usage"][0]["path"], "a.md");
    assert_eq!(report["baseline_usage"][0]["state"], "unused", "{report}");
    let blocked = project.run(&["--write-baseline", "partial.json", "a.md"]);
    assert_eq!(blocked.code, Some(2));
    assert!(!project.0.path().join("partial.json").exists());
}

#[test]
fn a_baseline_tells_two_whole_file_findings_apart() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    project.write("a.md", "One.\n");
    project.write("messages.txt", "first");
    let written = project.run(&["--write-baseline", "baseline.json", "a.md"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let accepted = project.json(&["--baseline", "baseline.json", "a.md"]);
    assert_eq!(accepted.code, Some(0), "{}", accepted.stderr);
    project.write("messages.txt", "first\nsecond");
    let run = project.json(&["--baseline", "baseline.json", "a.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.findings(), ["a.md: second"]);
}

#[test]
fn a_file_set_rule_depends_on_its_declared_files() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    manifest["rules"]["check"]["implementation_files"] = json!(["messages.txt"]);
    project.write("project.json", manifest.to_string());
    project.write("a.md", "One.");
    project.write("messages.txt", "first");
    let written = project.run(&["--write-baseline", "baseline.json", "a.md"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let args = ["--baseline", "baseline.json", "a.md"];
    assert_eq!(project.json(&args).code, Some(0));
    project.write("messages.txt", "first\n");
    let changed = project.json(&args);
    assert_eq!(changed.findings(), ["a.md: first"]);
    assert_eq!(
        changed.report()["baseline_usage"][0]["reason"],
        "evaluation identity changed"
    );
}

fn check_workflow_baseline(project: &Project, args: &[&str]) {
    let written = project.run(&[&["--write-baseline", "baseline.json"][..], args].concat());
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let bytes = fs::read(project.0.path().join("baseline.json")).unwrap();
    let baseline: Value = serde_json::from_slice(&bytes).unwrap();
    let entries = baseline["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries.contains_key("ci/c.yml"));
    let matched = project.json(&[&["--baseline", "baseline.json"][..], args].concat());
    assert_eq!(
        matched.code,
        Some(0),
        "{}{}",
        matched.stdout,
        matched.stderr
    );
    assert_eq!(matched.findings(), [""; 0]);
    assert_eq!(matched.report()["file_sets"][0]["rule"], ACTIONS);
}

#[test]
fn workflow_baselines_allow_unrelated_media() {
    use omnicaliber_core::formats::Format;

    let project = Project::example();
    let media: Vec<_> = Format::all()
        .filter(|format| !format.is_text())
        .flat_map(Format::extensions)
        .map(|extension| format!("other.{extension}"))
        .collect();
    for path in &media {
        project.write(path, b"no adapter should read this");
    }
    resvg::tiny_skia::Pixmap::new(8, 4)
        .unwrap()
        .save_png(project.0.path().join("other.png"))
        .unwrap();
    let mut args = vec!["ci/a.yml"];
    args.extend(media.iter().map(String::as_str));
    let configure = |rule: &str, files: &[&str]| {
        project.configure(&json!({
            ACTIONS: {"sets": {"workflows": {"files": files}}},
            (rule): {}
        }));
    };
    for rule in [
        "omnicaliber/unused-suppression",
        "omnicaliber/heading-increment",
    ] {
        configure(rule, &["ci/*.yml"]);
        check_workflow_baseline(&project, &args);
    }

    let baseline = project.0.path().join("baseline.json");
    let original = fs::read(&baseline).unwrap();
    for (rule, files) in [
        ("omnicaliber/pdf-title-required", &["ci/*.yml"][..]),
        (
            "omnicaliber/unused-suppression",
            &["ci/*.yml", "other.pdf"][..],
        ),
    ] {
        configure(rule, files);
        for flag in ["--baseline", "--write-baseline"] {
            let run = project.run(&[flag, "baseline.json", "ci/a.yml", "other.pdf"]);
            assert_eq!(run.code, Some(2));
            assert!(
                run.stderr
                    .contains("other.pdf: baselines are not supported"),
                "{}",
                run.stderr
            );
            assert_eq!(fs::read(&baseline).unwrap(), original);
        }
    }
}

#[test]
fn workflow_baselines_allow_an_unrelated_website_capture() {
    use omnicaliber_core::artifacts::evidence::Snapshot;

    let project = Project::example();
    project.configure_all(&json!({
        "exclude": ["ci"],
        "rules": {
            ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}},
            "omnicaliber/heading-increment": {}
        }
    }));
    let source = br#"{"version":1,"records":[],"errors":[]}"#;
    project.write("image-alt-contexts.json", source);
    project.write(
        "manifest.json",
        json!({
            "version": 1, "complete": true, "errors": [],
            "artifacts": [{"path": "image-alt-contexts.json", "bytes": source.len(),
                           "sha256": Snapshot::new(source).digest()}]
        })
        .to_string(),
    );
    check_workflow_baseline(
        &project,
        &["--format", "website", "image-alt-contexts.json", "ci"],
    );
}

#[test]
fn a_baseline_ignores_related_evidence_and_other_members() {
    let project = Project::example();
    let written = project.run(&["--write-baseline", "baseline.json", "ci"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    project.write("ci/0.yml", workflow("actions/checkout@v5"));
    project.write("ci/z.yml", workflow("actions/cache@v5"));
    let run = project.json(&["--baseline", "baseline.json", "ci/a.yml"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.findings(), [""; 0]);
}

#[test]
fn a_baseline_needs_every_member_below_the_current_directory() {
    let project = Project::example();
    project.write("docs/guide.yml", "title: Guide\n");
    project.configure(&json!({ACTIONS: {
        "sets": {"workflows": {"files": ["ci/*.yml", "docs/*.yml"]}}
    }}));
    for option in ["--baseline", "--write-baseline"] {
        project.write("docs/baseline.json", "{\"version\": 4, \"entries\": {}}");
        let mut command = project.command(&[
            "--config",
            "../omnicaliber.json",
            option,
            "baseline.json",
            "guide.yml",
        ]);
        command.current_dir(project.0.path().join("docs"));
        let run = finish(command);
        assert_eq!(run.code, Some(2), "{}", run.stdout);
        assert!(
            run.stderr
                .contains("run from the configuration's directory"),
            "{option}: {}",
            run.stderr
        );
    }
}

#[test]
fn an_optional_set_can_be_empty_when_another_set_triggers_the_rule() {
    let project = Project::example();
    project.flags();
    project.configure(&json!({"project/flag-has-entry": {"sets": {
        "usages": {"optional_files": ["other/*.ts"]},
        "registry": {"files": ["flags.json"]}
    }}}));
    let run = project.json(&["flags.json"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let set = &run.report()["file_sets"][0]["sets"]["usages"];
    assert_eq!(set["complete"], true);
    assert_eq!(set["members"], json!([]));
}

#[test]
fn optional_patterns_allow_absence_but_check_new_members() {
    let project = Project::example();
    project.configure(&json!({ACTIONS: {
        "sets": {"workflows": {"files": ["ci/*.yml"], "optional_files": ["deploy/*.yml"]}}
    }}));
    project.write("ci/c.yml", workflow("actions/checkout@v5"));
    let check = || project.json(&["ci/a.yml"]);
    assert_eq!(check().code, Some(0));
    project.write("deploy/new.yml", workflow("actions/checkout@v4"));
    let added = project.json(&["--pre-commit", "--force-exclude", "--", "deploy/new.yml"]);
    assert_eq!(added.code, Some(1), "{}", added.stdout);
    assert!(
        added
            .findings()
            .iter()
            .any(|line| line.starts_with("deploy/new.yml:"))
    );
    project.write("deploy/new.yml", b"\xff");
    let broken = check();
    assert_eq!(broken.code, Some(2));
    assert_eq!(
        broken.report()["file_sets"][0]["sets"]["workflows"]["complete"],
        false
    );
}

#[test]
fn selection_requires_each_rule_even_for_member_only_inputs() {
    let project = Project::example();
    project.write("project.json", hosts::source_actions().to_string());
    project.configure(&json!({
        ACTIONS: {"sets": {"workflows": {"files": ["ci/*"]}}},
        "omnicaliber/no-em-dash": {},
    }));
    project.write("ci/d.unknown", workflow("actions/checkout@v5"));
    for mode in [
        &[][..],
        &["--selection", "strict"],
        &["--selection", "configured"],
    ] {
        for id in ["omnicaliber/no-em-dash", "omnicaliber/missing"] {
            let args = [mode, &["--rule", ACTIONS, "--rule", id, "ci/d.unknown"]].concat();
            let run = project.run(&args);
            assert_eq!(run.code, Some(2), "{args:?}: {}", run.stdout);
            assert!(run.stderr.contains(id), "{}", run.stderr);
        }
    }
}

#[test]
fn an_empty_required_pattern_preserves_independent_override_errors() {
    let project = Project::example();
    project.configure_all(&json!({
        "rules": {ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml", "missing/*.yml"]}}}},
        "overrides": [{"files": ["old/*.md"], "rules": {}}]
    }));
    let run = project.json(&["--error-on", "unmatched-override", "ci/a.yml"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("missing/*.yml"));
    let notes = &run.report()["command"]["notifications"];
    assert_eq!(notes.as_array().unwrap().len(), 1, "{notes}");
    assert_eq!(notes[0]["kind"], "unmatched_override");
}

#[test]
fn a_pattern_without_a_file_fails_every_run() {
    let project = Project::example();
    project.configure(&json!({ACTIONS: {
        "sets": {"workflows": {"files": ["ci/*.yml", "deploy/*.yml"]}}
    }}));
    project.write("readme.md", "Text.\n");
    for input in ["readme.md", "ci/a.yml"] {
        let run = project.json(&[input]);
        assert_eq!(run.code, Some(2), "{input}");
        let expected = format!("{ACTIONS}: set workflows: \"deploy/*.yml\" matches no file");
        assert!(run.stderr.contains(&expected), "{}", run.stderr);
        let set = &run.report()["file_sets"][0]["sets"]["workflows"];
        assert_eq!(set["complete"], false, "{set}");
    }
}

#[test]
fn rule_coverage_counts_one_comparison_even_for_multiple_members() {
    let project = Project::example();
    project.write("readme.md", "Text.\n");
    let row = |file: &str| {
        project.json(&["--rule-coverage", file]).report()["rule_coverage"][ACTIONS].clone()
    };
    assert_eq!(row("readme.md")["status"], "no_members");
    let audit = project.json(&["--error-on", "ineligible-rule", "readme.md"]);
    assert_eq!(audit.code, Some(2));
    assert!(audit.stderr.contains(ACTIONS), "{}", audit.stderr);
    let required = project.run(&["--require-complete", ACTIONS, "ci/a.yml"]);
    assert_eq!(required.code, Some(2));
    assert!(
        required.stderr.contains("file sets compare once"),
        "{}",
        required.stderr
    );
    let compared = row("ci");
    assert_eq!(compared["status"], "compared");
    assert_eq!(compared["completed"], 1);
    project.write("ci/d.yml", b"\xff\xfe");
    assert_eq!(row("ci/a.yml")["status"], "incomplete");
}

#[test]
fn a_run_without_a_member_skips_the_rule() {
    let project = Project::example();
    project.write("readme.md", "Text.\n");
    let quiet = project.run(&["readme.md"]);
    assert_eq!(quiet.code, Some(0));
    assert!(!quiet.stderr.contains(ACTIONS), "{}", quiet.stderr);
    let skipped = project.json(&["readme.md"]);
    assert_eq!(skipped.code, Some(0), "{}", skipped.stderr);
    let expected = format!(
        "readme.md: skipped {ACTIONS}: checks sets of files, and this run has none of them"
    );
    assert!(!skipped.stderr.contains(&expected), "{}", skipped.stderr);
    let verbose = project.run(&["--verbose", "readme.md"]);
    assert!(verbose.stderr.contains(&expected), "{}", verbose.stderr);
    let report = skipped.report();
    assert_eq!(report["artifacts"][0]["skipped"][0]["rule"], ACTIONS);
    assert!(report["file_sets"].is_null(), "{report}");

    project.configure_all(&json!({"exclude": ["readme.md"], "rules": {
        ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}}
    }}));
    let unchecked = project.json(&["--verbose", "--force-exclude", "readme.md"]);
    assert_eq!(unchecked.code, Some(0), "{}", unchecked.stderr);
    let expected = format!("skipped {ACTIONS}: checks sets of files");
    assert!(unchecked.stderr.contains(&expected), "{}", unchecked.stderr);

    let configured = project.run(&["--selection", "configured", "--rule", ACTIONS, "readme.md"]);
    assert_eq!(configured.code, Some(2), "{}", configured.stdout);
    assert!(configured.stderr.contains(ACTIONS), "{}", configured.stderr);
    let named = project.run(&["--rule", ACTIONS, "readme.md"]);
    assert_eq!(named.code, Some(2), "{}", named.stdout);
    assert!(named.stderr.contains(ACTIONS), "{}", named.stderr);
    let mut command = project.command(&["--format", "yaml", "-"]);
    command.stdin(Stdio::null());
    assert_eq!(finish(command).code, Some(0));
}

#[test]
fn a_malformed_file_fails_whether_or_not_the_run_has_a_member() {
    let project = Project::example();
    project.write("broken.json", "{");
    for paths in [&["broken.json"][..], &["broken.json", "ci"]] {
        let run = project.run(paths);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(run.stderr.contains("broken.json: input:"), "{}", run.stderr);
    }
}

#[test]
fn a_directive_hides_the_finding_from_every_run() {
    let project = Project::example();
    let directive = format!("      # omnicaliber-disable-next-line {ACTIONS}\n      - uses");
    let hidden = workflow("actions/checkout@v4").replace("      - uses", &directive);
    project.write("ci/c.yml", hidden);
    for input in ["ci/a.yml", "ci/c.yml", "ci"] {
        let run = project.json(&[input]);
        assert_eq!(run.code, Some(0), "{input}: {}{}", run.stdout, run.stderr);
    }
    // Only the file that owns the finding can hide it.
    project.write("ci/c.yml", workflow("actions/checkout@v4"));
    project.write(
        "ci/a.yml",
        format!("# omnicaliber-disable\n{}", workflow("actions/checkout@v5")),
    );
    assert_eq!(
        project.json(&["ci"]).findings(),
        [format!("ci/c.yml: {MISMATCH}")]
    );
}

/// Reports a file's use of a word that another file defines.
const WORDS: &str = "
if r['operation'] == 'collect':
    at = r['source'].encode().find(b'duplicate')
    span = {'start': at, 'end': at + 9}
    fact = {'value': 1, 'location': {'kind': 'source', 'span': span}}
    result = {'facts': [fact] if at >= 0 else []}
else:
    files = [f for f in r['sets']['all']['files'] if f['facts']]
    found = [{'message': 'also elsewhere', 'primary':
        {'kind': 'fact', 'set': 'all', 'path': f['path'], 'index': 0}}
        for f in files if len(files) > 1]
    result = {'findings': found}
";

#[test]
fn both_code_comment_forms_hide_file_set_findings() {
    let files = ["a.py", "a.ts"];
    let project = Project::with_worker(&["source"], &files, WORDS);
    project.configure(&json!({
        "project/check": {"sets": {"all": {"files": files}}},
        "omnicaliber/unused-suppression": {},
    }));
    for file in files {
        project.write(file, "duplicate()\n");
    }
    let before = project.json(&files);
    assert_eq!(
        before.findings().len(),
        2,
        "{}{}",
        before.stdout,
        before.stderr
    );
    for (open, close) in [("", ""), ("<!-- ", " -->")] {
        for (file, marker) in [("a.py", "#"), ("a.ts", "//")] {
            project.write(file, format!("{marker} {open}omnicaliber-disable-next-line project/check: fixture{close}\nduplicate()\n"));
        }
        let run = project.json(&files);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    }
}

#[test]
fn unused_directives_are_judged_where_the_rule_was_complete() {
    let project = Project::with_worker(&["source"], &["*.md"], WORDS);
    let all = json!({"files": ["*.md"]});
    project.configure(&json!({
        "project/check": {"sets": {"all": all}},
        "omnicaliber/unused-suppression": {},
    }));
    let directive = "<!-- omnicaliber-disable-next-line project/check -->\n";
    project.write("a.md", format!("{directive}duplicate\n"));
    project.write("b.md", format!("{directive}duplicate\n"));
    project.write("c.md", format!("{directive}single\n"));
    let run = project.json(&["."]);
    let found = run.findings();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("c.md: "), "{found:?}");

    // A bare directive that hides one of the rule's findings is in use too.
    project.write(
        "a.md",
        "<!-- omnicaliber-disable-next-line -->\nduplicate\n",
    );
    assert_eq!(project.json(&["."]).findings(), found);

    project.write("d.md", b"\xff");
    let incomplete = project.json(&["a.md", "b.md", "c.md"]);
    assert_eq!(incomplete.code, Some(2));
    assert_eq!(incomplete.findings(), [""; 0], "{}", incomplete.stdout);
}

#[test]
fn overrides_apply_to_the_files_that_own_findings() {
    let project = Project::example();
    let rule = json!({"sets": {"workflows": {"files": ["ci/*.yml"]}}});
    let configure = |patch: &Value| {
        project.configure_all(&json!({
            "exclude": ["ci"],
            "rules": {ACTIONS: rule},
            "overrides": [{"files": ["ci/c.yml"], "rules": {ACTIONS: patch}}],
        }));
    };
    configure(&json!({"severity": "warning"}));
    project.write("readme.md", "Clean.");
    let focused = project.json(&["--error-on", "unmatched-override", "readme.md"]);
    assert_eq!(focused.code, Some(0), "{}", focused.stderr);
    assert!(focused.report().get("file_sets").is_none());
    // The top-level `exclude` keeps the file out of the run, but not out of the set.
    let run = project.json(&["."]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.findings(), [format!("ci/c.yml: {MISMATCH}")]);
    assert!(!run.stderr.contains("overrides[0]"), "{}", run.stderr);

    configure(&json!({"enabled": false}));
    let run = project.json(&["ci/a.yml"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.findings(), [""; 0]);
    let members = &run.report()["file_sets"][0]["sets"]["workflows"]["members"];
    assert_eq!(members.as_array().unwrap().len(), 3);
}

#[test]
fn filters_on_the_inputs_do_not_filter_the_sets() {
    let project = Project::example();
    project.write("project.json", hosts::source_actions().to_string());
    project.write("ci/a.unknown", "uses: actions/checkout@v5\n");
    let rule = json!({"sets": {"workflows": {"files": ["ci/*"]}}});
    project.configure_all(&json!({"exclude": ["ci/a.yml"], "rules": {ACTIONS: rule}}));
    let expected = [format!("ci/c.yml: {MISMATCH}")];
    // No file is left to check on its own.
    for selection in [&[][..], &["--rule", ACTIONS]] {
        let forced = project.json(&[selection, &["--force-exclude", "ci/a.yml"]].concat());
        assert_eq!(forced.code, Some(1), "{}", forced.stderr);
        assert_eq!(forced.findings(), expected);
    }

    let unknown = project.json(&["ci/a.unknown"]);
    assert_eq!(unknown.code, Some(1), "{}", unknown.stderr);
    assert_eq!(unknown.findings(), expected);

    project.write("data/a.unknown", "uses: actions/checkout@v5\n");
    project.write("other/a.unknown", "uses: actions/checkout@v5\n");
    let files = json!(["ci/*", "data/a.unknown"]);
    let rule = json!({"sets": {"workflows": {"files": files}}});
    project.configure(&json!({ACTIONS: rule}));
    for input in ["data", "data/*"] {
        let run = project.json(&[input]);
        assert_eq!(run.code, Some(1), "{input}: {}", run.stderr);
        assert_eq!(run.findings(), expected);
    }
    let run = project.json(&["other"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("no lintable files"), "{}", run.stderr);
}

/// Adds a document rule that replaces `duplicate` to [`WORDS`].
fn fixing() -> Project {
    let body = format!(
        "
if r['export'] == 'replace':
    text = r['source'].encode()
    at = text.find(b'duplicate')
    span = {{'start': at, 'end': at + 9}}
    fix = {{'safety': 'safe', 'edits': [{{'span': span, 'replacement': 'single'}}]}}
    place = {{'kind': 'source', 'span': span}}
    found = [{{'message': 'replace it', 'location': place, 'fix': fix}}]
    result = {{'findings': found if at >= 0 else []}}
el{}",
        WORDS.trim_start()
    );
    let project = Project::with_worker(&["source"], &["*.md"], &body);
    let schema = json!({"type": "object"});
    let manifest = fs::read_to_string(project.0.path().join("project.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["rules"]["replace"] = json!({"requires": ["source"], "options_schema": schema});
    project.write("project.json", manifest.to_string());
    project.configure(&json!({
        "project/check": {"sets": {"all": {"files": ["*.md"]}}},
        "project/replace": {"severity": "warning"},
    }));
    project.write("a.md", "duplicate\n");
    project.write("b.md", "duplicate\n");
    project
}

#[test]
fn fixes_are_compared_as_fixed_text() {
    let project = fixing();
    assert_eq!(project.run(&["."]).code, Some(1));
    let dry = project.run(&["--fix-dry-run", "a.md"]);
    assert_eq!(dry.code, Some(0), "{}{}", dry.stdout, dry.stderr);
    assert!(dry.stdout.contains("+single"), "{}", dry.stdout);
    assert!(!dry.stdout.contains("also elsewhere"), "{}", dry.stdout);
    let text = |name: &str| fs::read_to_string(project.0.path().join(name)).unwrap();
    assert_eq!(text("a.md"), "duplicate\n");
    let fixed = project.run(&["--fix", "a.md", "b.md"]);
    assert_eq!(fixed.code, Some(0), "{}{}", fixed.stdout, fixed.stderr);
    assert_eq!(
        (text("a.md"), text("b.md")),
        ("single\n".into(), "single\n".into())
    );
}

#[test]
fn planning_runs_collection_and_comparison_while_describe_only_lists_sets() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        "open('ran','a').write(r['operation'] + '\\n')\nresult = {'facts': []} if r['operation'] == 'collect' else {'findings': []}",
    );
    project.write("a.md", "One.\n");
    let budget = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/budget.json5");
    let plan = project.run(&["--plan", "--budget", budget.to_str().unwrap(), "a.md"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    let set = &plan.report()["file_sets"][0]["sets"]["all"];
    assert_eq!(set["files"], json!(["*.md"]), "{}", plan.stdout);
    assert_eq!(set["members"][0]["path"], "a.md");
    assert_eq!(
        fs::read_to_string(project.0.path().join("ran")).unwrap(),
        "collect\ncompare\n"
    );
    fs::remove_file(project.0.path().join("ran")).unwrap();

    let described = project.invoke(&["describe", "a.md"]).report();
    let rule = &described["files"][0]["rules"][0];
    assert_eq!(rule["id"], "project/check", "{described}");
    assert_eq!(rule["locality"], "project");
    assert_eq!(rule["sets"]["all"]["files"], json!(["*.md"]));
    assert!(!project.0.path().join("ran").exists());
}

/// Each path lists the rule only if a run on that path alone would need it.
#[test]
fn describe_lists_a_file_set_rule_for_the_paths_that_need_it() {
    let project = Project::example();
    project.configure(&json!({
        ACTIONS: {"sets": {"workflows": {"files": ["ci/*"]}}},
        "omnicaliber/no-em-dash": {},
    }));
    project.write("ci/d.unknown", workflow("actions/checkout@v5"));
    project.write("readme.md", "Text.\n");
    let files = ["readme.md", "ci/d.unknown", "ci/a.yml"];
    let args = [&["describe"], &files[..]].concat();
    let command = project.invoke(&args);
    let note = format!("readme.md: skipped {ACTIONS}: checks sets of files");
    assert!(command.stderr.contains(&note), "{}", command.stderr);
    let command = command.report();
    let mut server = Server::start(project.0.path());
    let tool = server.call("describe", &json!({"paths": files}));
    for described in [command, tool] {
        let listed: Vec<_> = described["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                let rules = file["rules"].as_array().unwrap().iter();
                (&file["path"], rules.map(|rule| &rule["id"]).collect())
            })
            .collect::<Vec<(_, Vec<_>)>>();
        assert_eq!(
            listed[0],
            (&json!("readme.md"), vec![&json!("omnicaliber/no-em-dash")])
        );
        assert_eq!(listed[1], (&json!("ci/d.unknown"), vec![&json!(ACTIONS)]));
        assert_eq!(listed[2].0, "ci/a.yml");
        assert!(listed[2].1.contains(&&json!(ACTIONS)), "{described}");
    }
}

#[test]
fn describe_includes_planned_members_but_respects_exclusions_and_ignores() {
    let project = Project::example();
    project.configure(&json!({
        ACTIONS: {"sets": {"workflows": {"files": ["ci/**/*.yml"], "exclude": ["ci/skip.yml"]}}}
    }));
    project.write("ci/.gitignore", "ignored/\nlocal.yml\n");
    let paths = [
        "ci/new/jobs.yml",
        "ci/skip.yml",
        "ci/ignored/a.yml",
        "ci/local.yml",
        "other.yml",
    ];
    let command = project.invoke(&[&["describe"][..], &paths].concat());
    let mut server = Server::start(project.0.path());
    let tool = server.call("describe", &json!({"paths": paths}));
    for result in [command.report(), tool] {
        let matched: Vec<_> = result["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|file| {
                file["rules"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|rule| rule["id"] == ACTIONS)
            })
            .map(|file| file["path"].as_str().unwrap())
            .collect();
        assert_eq!(matched, [paths[0]]);
    }
    let guidance = project.invoke(&[
        "describe",
        "--rule",
        ACTIONS,
        "--output-format",
        "guidance",
        paths[0],
    ]);
    assert_eq!(guidance.code, Some(0), "{}", guidance.stderr);
    assert!(guidance.stdout.contains(ACTIONS));
    assert!(!project.0.path().join(paths[0]).exists());
    let check = project.run(&["--rule", ACTIONS, paths[0]]);
    assert_eq!(check.code, Some(2), "{}", check.stderr);
    assert!(
        check.stderr.contains("checks sets of files"),
        "{}",
        check.stderr
    );
}

#[test]
fn describe_resolves_a_planned_directory_from_a_subdirectory() {
    let project = Project::example();
    project.configure(&json!({
        ACTIONS: {"sets": {"workflows": {"files": ["ci/**/*.yml"]}}}
    }));
    project.write("docs/readme.md", "");
    let mut command = project.cli(&[
        "describe",
        "--config",
        "../omnicaliber.json",
        "--rule",
        ACTIONS,
        "../ci/new/jobs.yml",
    ]);
    command.current_dir(project.0.path().join("docs"));
    let result = finish(command);
    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(result.report()["files"][0]["rules"][0]["id"], ACTIONS);
}

#[test]
fn invalid_results_fail_only_what_they_concern() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        "
at = {'kind': 'file', 'path': 'a.md'}
if r['operation'] == 'collect':
    bad = {'kind': 'source', 'span': {'start': 0, 'end': 999}}
    result = {'facts': [{'value': 1}] + ([{'value': 2, 'location': bad}] if r['path'] == 'b.md' else [])}
else:
    result = {'findings': [
        {'message': 'held', 'primary': at},
        {'message': 'kept', 'primary': at},
        {'message': 'kept', 'primary': at, 'requires_complete': []},
        {'message': 'kept', 'primary': at, 'requires_complete': []},
        {'message': 'unknown set', 'primary': at, 'requires_complete': ['other']},
        {'message': 'unknown file', 'primary': {'kind': 'file', 'path': 'x.md'}},
        {'message': 'unknown fact', 'primary': {'kind': 'fact', 'set': 'all', 'path': 'a.md', 'index': 7}},
        {'message': 'fixed', 'primary': at, 'requires_complete': [], 'fix': {}},
    ], 'errors': ['undecided']}
",
    );
    project.write("a.md", "One.\n");
    project.write("b.md", "Two.\n");
    let run = project.json(&["a.md"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(run.findings(), ["a.md: kept"]);
    let failures = run.failures().join("\n");
    for expected in [
        "set all is incomplete: b.md: facts[1]:",
        "1 finding withheld",
        "findings[4]",
        "findings[5]",
        "findings[6]",
        "findings[7]",
        "undecided",
    ] {
        assert!(failures.contains(expected), "{expected}: {failures}");
    }
}

#[test]
fn sarif_has_related_locations_and_failures() {
    let project = Project::example();
    let run = project
        .run(&["--output-format", "sarif", "ci/a.yml"])
        .report();
    let result = &run["runs"][0]["results"][0];
    let uri = |location: &Value| location["physicalLocation"]["artifactLocation"]["uri"].clone();
    assert_eq!(uri(&result["locations"][0]), "ci/c.yml");
    assert_eq!(uri(&result["relatedLocations"][0]), "ci/a.yml");
    project.write("ci/d.yml", b"\xff");
    let run = project
        .run(&["--output-format", "sarif", "ci/a.yml"])
        .report();
    let invocation = &run["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    let notifications = invocation["toolExecutionNotifications"].to_string();
    assert!(
        notifications.contains("set workflows is incomplete"),
        "{notifications}"
    );
}

#[test]
fn mistakes_in_a_declaration_fail_loading() {
    let sets = json!({"all": {"files": ["*.md"]}});
    let declared = json!({"sets": {"all": {"requires": ["source"]}}});
    let with = |base: &Value, key: &str, value: Value| {
        let mut changed = base.clone();
        changed[key] = value;
        changed
    };
    let entry = json!({"sets": sets});
    for (rule, entry, expected) in [
        (&declared, json!({}), "the rule needs the files of this set"),
        (
            &declared,
            json!({"enabled": false}),
            "the rule needs the files of this set",
        ),
        (
            &declared,
            json!({"sets": {"all": {"files": ["*.md"]}, "more": {"files": ["*.md"]}}}),
            "declares no such set",
        ),
        (
            &declared,
            json!({"sets": {"all": {"files": []}}}),
            "files and optional_files must not both be empty",
        ),
        (
            &declared,
            json!({"sets": {"all": {"files": ["!a.md"]}}}),
            "negated patterns",
        ),
        (
            &declared,
            with(&entry, "requires", json!("genre/guide@1")),
            "projections and requires",
        ),
        (
            &with(&declared, "requires", json!(["prose"])),
            entry.clone(),
            "top-level requires",
        ),
        (
            &with(&declared, "services", json!(["omnicaliber/decisions@1"])),
            entry.clone(),
            "host-managed decisions",
        ),
        (
            &json!({"sets": {"all": {"requires": ["omnicaliber/headings@1"]}}}),
            entry.clone(),
            "requires must list any of",
        ),
        (
            &json!({"requires": ["source"]}),
            entry.clone(),
            "declares no sets",
        ),
    ] {
        let project = Project::with_worker(&["source"], &["*.md"], "result = {}");
        project.write("a.md", "One.\n");
        let rule = with(rule, "options_schema", json!({"type": "object"}));
        project.write(
            "project.json",
            json!({"protocol": 2, "id": "project", "version": "1.0.0",
                "command": ["python3", "./worker.py"], "rules": {"check": rule}})
            .to_string(),
        );
        project.configure(&json!({"project/check": entry}));
        let run = project.run(&["a.md"]);
        assert_eq!(run.code, Some(2), "{expected}: {}", run.stdout);
        assert!(run.stderr.contains(expected), "{expected}: {}", run.stderr);
    }

    let project = Project::example();
    project.configure_all(&json!({
        "rules": {ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}}},
        "overrides": [{"files": ["ci/a.yml"], "rules": {ACTIONS: {"options": {}}}}],
    }));
    let run = project.run(&["ci/a.yml"]);
    assert_eq!(run.code, Some(2), "{}", run.stdout);
    assert!(run.stderr.contains("severity"), "{}", run.stderr);
}

#[test]
fn a_rule_test_replaces_one_member() {
    let project = Project::example();
    let expected = json!([{"finding": ACTIONS, "substring": "actions/checkout@v4"}]);
    let case = |name: &str, text: &str, expect: &Value| json!({"rule": ACTIONS, "name": name, "path": "ci/c.yml", "text": text, "expect": expect});
    let cases = [
        case("same version", &workflow("actions/checkout@v5"), &json!([])),
        case("in another file", "on: push\n", &expected),
        case("missed", "on: push\n", &json!([])),
        case("incomplete", &workflow("broken"), &json!([])),
    ];
    project.write("ci/b.yml", workflow("actions/checkout@v4"));
    project.write("ci/0.yml", workflow("actions/checkout@v5"));
    project.write(
        "cases.json",
        json!({"config": "omnicaliber.json", "cases": cases}).to_string(),
    );
    let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    for (name, status) in [
        ("same version", "FAIL"),
        ("in another file", "ok"),
        ("missed", "FAIL"),
        ("incomplete", "FAIL"),
    ] {
        let expected = format!("{status} {ACTIONS} :: {name}");
        assert!(run.stdout.contains(&expected), "{expected}: {}", run.stdout);
    }
    assert!(
        run.stdout.contains("'broken' has no version"),
        "{}",
        run.stdout
    );
}

/// A fixture without a `path` is checked as the file that it is, wherever the command runs.
#[test]
fn a_fixture_keeps_its_place_from_another_directory() {
    let project = Project::example();
    let rules = json!({"omnicaliber/no-em-dash": {}});
    project.configure_all(&json!({
        "rules": rules,
        "overrides": [{"files": ["off/*"], "rules": {"omnicaliber/no-em-dash": {"enabled": false}}}],
    }));
    project.write("on/a.md", "A — day.\n");
    project.write("off/a.md", "A — day.\n");
    let found = json!([{"finding": "omnicaliber/no-em-dash", "substring": "—"}]);
    let cases = json!([
        {"rule": "omnicaliber/no-em-dash", "name": "on", "fixture": "on/a.md", "expect": found},
        {"rule": "omnicaliber/no-em-dash", "name": "off", "fixture": "off/a.md", "expect": []},
    ]);
    let suite = json!({
        "config": "omnicaliber.json", "cases": cases
    });
    project.write("cases.json", suite.to_string());
    let root = project.0.path();
    let name = Path::new(root.file_name().unwrap()).join("cases.json");
    let mut command = project.cli(&["plugin", "test-suite", name.to_str().unwrap()]);
    command.current_dir(root.parent().unwrap());
    let run = finish(command);
    for line in [
        "ok omnicaliber/no-em-dash :: on",
        "FAIL omnicaliber/no-em-dash :: off",
        "disabled",
    ] {
        assert!(
            run.stdout.contains(line),
            "{line}: {}{}",
            run.stdout,
            run.stderr
        );
    }
}

/// No format reads the file, so only the file-set rule does, as on the command line.
#[test]
fn a_rule_test_reads_a_member_with_an_unknown_extension() {
    let project = Project::example();
    project.write("project.json", hosts::source_actions().to_string());
    let sets = json!({"workflows": {"files": ["ci/*"]}});
    let rules = json!({ACTIONS: {"sets": sets}});
    project.configure(&rules);
    project.write("ci/c.yml", workflow("actions/checkout@v5"));
    project.write("ci/d.unknown", workflow("actions/checkout@v4"));
    let new = workflow("actions/checkout@v5");
    let found = json!([{"finding": ACTIONS, "substring": "actions/checkout@v4"}]);
    let cases = json!([
        {"rule": ACTIONS, "name": "old", "path": "ci/d.unknown", "text": workflow("actions/checkout@v4"),
            "expect": found},
        {"rule": ACTIONS, "name": "missed", "path": "ci/d.unknown", "text": workflow("actions/checkout@v4"),
            "expect": []},
        {"rule": ACTIONS, "name": "new", "path": "ci/d.unknown", "text": new, "expect": [], "fixed": new},
        {"rule": ACTIONS, "name": "in another file", "path": "ci/a.yml", "text": new, "expect": found},
        {"rule": ACTIONS, "name": "not a member", "path": "other/d.unknown", "text": new, "expect": []},
    ]);
    project.write(
        "cases.json",
        json!({"config": "omnicaliber.json", "cases": cases}).to_string(),
    );
    let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    for (name, status) in [
        ("old", "ok"),
        ("missed", "FAIL"),
        ("new", "ok"),
        ("in another file", "ok"),
        ("not a member", "FAIL"),
    ] {
        let expected = format!("{status} {ACTIONS} :: {name}");
        assert!(run.stdout.contains(&expected), "{expected}: {}", run.stdout);
    }

    assert!(
        run.stdout.contains("this run has none of them"),
        "{}",
        run.stdout
    );

    // An override that turns the rule off hides only the findings in the case's file,
    // whether or not a format reads it. The rule still compares the others.
    project.configure_all(&json!({
        "rules": rules,
        "overrides": [{
            "files": ["ci/a.yml", "ci/d.unknown"], "rules": {ACTIONS: {"enabled": false}}
        }],
    }));
    project.write("ci/b.yml", workflow("actions/checkout@v4"));
    let off = |path: &str, text: &str, expect: &Value| {
        json!({"rule": ACTIONS, "name": format!("{path} {}", expect.as_array().unwrap().len()),
            "path": path, "text": text, "expect": expect})
    };
    let cases = [
        off("ci/a.yml", &new, &found),
        off("ci/d.unknown", &new, &found),
        off("ci/a.yml", &new, &json!([])),
    ];
    project.write(
        "cases.json",
        json!({"config": "omnicaliber.json", "cases": cases}).to_string(),
    );
    let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
    for (name, status) in [
        ("ci/a.yml 1", "ok"),
        ("ci/d.unknown 1", "ok"),
        ("ci/a.yml 0", "FAIL"),
    ] {
        let expected = format!("{status} {ACTIONS} :: {name}");
        assert!(run.stdout.contains(&expected), "{expected}: {}", run.stdout);
    }
}

#[test]
fn watching_notices_a_new_member_beside_the_others() {
    let project = Project::example();
    project.write("ci/c.yml", workflow("actions/checkout@v5"));
    let (_running, reports) = stream(project.command(&[
        "--watch",
        "--watch-refresh-seconds",
        "3600",
        "--output-format",
        "json",
        "ci/a.yml",
    ]));
    let until = |expected: &[String]| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let report = reports.recv_timeout(left).expect("a report in time");
            if findings(&report) == expected {
                return;
            }
        }
    };
    until(&[]);
    project.write("ci/new.yml", workflow("actions/checkout@v4"));
    until(&[format!("ci/new.yml: {MISMATCH}")]);
    // An edit to a member that the command didn't name counts too.
    project.write("ci/new.yml", workflow("actions/checkout@v5"));
    until(&[]);
}

#[test]
fn the_server_gives_the_findings_of_the_command_line() {
    let project = Project::example();
    project.write("readme.md", "Text.\n");
    let mut server = Server::start(project.0.path());
    let result = server.call("lint", &json!({"paths": ["ci/a.yml"]}));
    assert_eq!(result["findings"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["findings"][0]["path"], "ci/c.yml");
    assert_eq!(result["findings"][0]["message"], MISMATCH);
    assert_eq!(result["findings"][0]["line"], 5);
    assert_eq!(result["blocking"], true);
    assert_eq!(result["incomplete"], false);
    let skipped = server.call("lint", &json!({"paths": ["readme.md"]}));
    assert_eq!(
        skipped["skipped"][0]["rules"],
        json!([ACTIONS]),
        "{skipped}"
    );
    let described = server.call("describe", &json!({"paths": ["ci/a.yml"]}));
    let rule = &described["files"][0]["rules"][0];
    assert_eq!(rule["sets"]["workflows"]["files"], json!(["ci/*.yml"]));

    project.write("ci/d.yml", b"\xff");
    let incomplete = server.call("lint", &json!({"paths": ["ci/a.yml"]}));
    assert_eq!(incomplete["incomplete"], true, "{incomplete}");
    let errors = incomplete["errors"].to_string();
    assert!(errors.contains("set workflows is incomplete"), "{errors}");
}

#[test]
fn the_server_compares_proposed_text() {
    let project = fixing();
    let mut server = Server::start(project.0.path());
    let one = server.call("fix", &json!({"paths": ["a.md"]}));
    assert_eq!(one["files"][0]["proposal"]["proposed_content"], "single\n");
    assert_eq!(one["findings"], json!([]), "{one}");
    assert_eq!(one["incomplete"], false, "{one}");
    let text = fs::read_to_string(project.0.path().join("a.md")).unwrap();
    assert_eq!(text, "duplicate\n");
}

/// A member with an unknown extension has the finding, so no file check reports it.
#[test]
fn the_server_reports_a_named_member_with_an_unknown_extension() {
    let project = Project::example();
    project.write("project.json", hosts::source_actions().to_string());
    project.configure(&json!({ACTIONS: {"sets": {"workflows": {"files": ["ci/*"]}}}}));
    project.write("ci/c.yml", workflow("actions/checkout@v5"));
    project.write("ci/d.unknown", workflow("actions/checkout@v4"));
    let expected = [format!("ci/d.unknown: {MISMATCH}")];
    let command = project.json(&["ci/d.unknown"]);
    assert_eq!(command.findings(), expected, "{}", command.stderr);
    let mut server = Server::start(project.0.path());
    for tool in ["lint", "fix"] {
        for paths in [json!(["ci/d.unknown"]), json!(["ci/a.yml", "ci/d.unknown"])] {
            let result = server.call(tool, &json!({"paths": paths}));
            assert_eq!(
                result["findings"].as_array().unwrap().len(),
                1,
                "{tool}: {result}"
            );
            assert_eq!(result["findings"][0]["path"], "ci/d.unknown");
            assert_eq!(result["errors"], json!([]), "{tool}: {result}");
            assert_eq!(result["incomplete"], false, "{tool}: {result}");
        }
    }
    let fixed = server.call("fix", &json!({"paths": ["ci/d.unknown"]}));
    assert_eq!(
        fixed["files"],
        json!([{"path": "ci/d.unknown", "proposal": null}])
    );
}

/// Each worker process appends its identity to `workers.txt`.
#[test]
fn jobs_limit_the_workers_that_collect() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        "
import os, time
with open('workers.txt', 'a') as log:
    log.write(f'{os.getpid()}\\n')
time.sleep(0.02)
result = {'facts': []} if r['operation'] == 'collect' else {'findings': []}
",
    );
    for index in 0..12 {
        project.write(&format!("{index}.md"), "Text.\n");
    }
    let run = project.json(&["--jobs", "1", "0.md"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let log = fs::read_to_string(project.0.path().join("workers.txt")).unwrap();
    let workers: std::collections::HashSet<_> = log.lines().collect();
    assert_eq!(workers.len(), 1, "{log}");
}

/// A reusable workflow or an action in the same repository has no version to compare.
#[test]
fn local_actions_need_no_version() {
    let project = Project::example();
    project.write("ci/c.yml", workflow("$/.github/workflows/build.yml"));
    project.write("ci/d.yml", workflow("./actions/build"));
    let run = project.json(&["ci"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

#[test]
fn the_example_reports_its_mistakes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/file-sets");
    let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command.arg("check");
    command
        .current_dir(root)
        .args(["--output-format", "json", "."]);
    let run = finish(command);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(
        run.findings(),
        [
            "src/search.ts: flag 'fuzzy-search' isn't in the registry".to_owned(),
            format!("workflows/release.yml: {MISMATCH}"),
        ]
    );
}

/// The rule reads one text for each file, so it can't place findings or judge directives in
/// the different text that another name got.
#[cfg(unix)]
#[test]
fn a_dry_run_fails_the_rule_for_a_name_whose_text_it_did_not_read() {
    let project = Project::example();
    project.write("project.json", hosts::source_actions().to_string());
    project.configure_all(&json!({
        "rules": {
            ACTIONS: {"sets": {"workflows": {"files": ["*.md"]}}},
            "omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}},
        },
        "overrides": [{
            "files": ["link.md"],
            "rules": {"omnicaliber/preferred-terms": {"enabled": false}},
        }],
    }));
    project.write("a.md", "We utilize it.\n");
    std::os::unix::fs::symlink("a.md", project.0.path().join("link.md")).unwrap();
    for (files, other) in [
        (["a.md", "link.md"], "a.md"),
        (["link.md", "a.md"], "link.md"),
    ] {
        for name in files {
            let alone = project.run(&["--fix-dry-run", "--unsafe-fixes", name]);
            assert_eq!(alone.code, Some(0), "{}{}", alone.stdout, alone.stderr);
        }
        let both = project.run(&["--fix-dry-run", "--unsafe-fixes", files[0], files[1]]);
        assert_eq!(both.code, Some(2), "{}{}", both.stdout, both.stderr);
        let failures: Vec<_> = both
            .stderr
            .lines()
            .filter(|line| line.contains("under another name"))
            .collect();
        assert_eq!(failures.len(), 1, "{}", both.stderr);
        assert!(
            failures[0].contains(&format!("{other}: {ACTIONS}")),
            "{failures:?}"
        );
    }
}

#[test]
fn workflow_actions_ignore_shell_text() {
    let project = Project::example();
    project.write(
        "ci/c.yml",
        "jobs:
  build:
    steps:
      - run: |
          uses: actions/checkout@v2
      - uses: 'actions/checkout@v5'
",
    );
    let run = project.json(&["ci"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

#[test]
fn protected_members_report_attempts_even_without_duplicates() {
    let project = Project::with_worker(&["source"], &["*.md"], WORDS);
    project.configure_all(&json!({
        "rules":{"project/check":{"sets":{"all":{"files":["*.md"]}}}},
        "overrides":[{"files":["a.md","c.md"],"rules":{"project/check":{"allow_inline_suppression":false}}}]
    }));
    for (path, word) in [
        ("a.md", "duplicate"),
        ("b.md", "duplicate"),
        ("c.md", "single"),
    ] {
        project.write(
            path,
            format!("<!-- omnicaliber-disable: fixture -->\n{word}\n"),
        );
    }
    let run = project.json(&["."]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    let found = run.findings();
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found.iter().filter(|s| s.starts_with("a.md:")).count(), 2);
    assert!(found.iter().any(|s| s.starts_with("c.md:")));
}

fn check_list(project: &Project, args: &[&str], stdin: &[u8]) -> Run {
    project.write("stdin", stdin);
    let root = project.0.path();
    let mut child = project
        .command(args)
        .stdin(fs::File::open(root.join("stdin")).unwrap())
        .stdout(fs::File::create(root.join("stdout")).unwrap())
        .stderr(fs::File::create(root.join("stderr")).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Run {
                code: status.code(),
                stdout: fs::read_to_string(root.join("stdout")).unwrap(),
                stderr: fs::read_to_string(root.join("stderr")).unwrap(),
            };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("file list check timed out: {args:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn line_limit_project() -> Project {
    let project = Project(tempfile::tempdir().unwrap());
    project.write(
        "omnicaliber.json",
        common::only(json!({
            "rules": {"omnicaliber/max-lines": {"severity": "error", "options": {"max": 1}}}
        }))
        .to_string(),
    );
    project.write("limit.md", "first\nsecond\n");
    project
}

#[test]
fn files_from_warns_once_for_leading_dot_spellings() {
    let project = line_limit_project();
    let args = ["--no-env-file", "--no-cache", "--files-from", "-", "--null"];
    let run = check_list(&project, &args, b"limit.md\0./limit.md\0");
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.stdout.matches("omnicaliber/max-lines").count(), 1);
    assert_eq!(run.stderr.matches("warning: --files-from").count(), 1);
    assert!(run.stderr.contains(r#""limit.md" and "./limit.md""#));

    let repeat = check_list(&project, &args, b"limit.md\0limit.md\0");
    assert_eq!(repeat.code, Some(1));
    assert_eq!(repeat.stdout.matches("omnicaliber/max-lines").count(), 1);
    assert!(repeat.stderr.is_empty(), "{}", repeat.stderr);
}

#[test]
fn files_from_reports_redundant_paths_in_the_command() {
    let project = line_limit_project();
    project.write("ok.md", "ok\n");
    let list = b"./ok.md\nok.md\nok.md\n././ok.md\nlimit.md\n./limit.md";
    let run = check_list(
        &project,
        &["--output-format", "json", "--files-from", "-"],
        list,
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    assert_eq!(run.findings().len(), 1);
    let report = run.report();
    assert_eq!(report["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(report["artifacts"][0]["path"], "./ok.md");
    let notes = report["command"]["notifications"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["kind"], "redundant_path");
    assert_eq!(notes[0]["level"], "warning");
    assert_eq!(notes[0]["path"], "./ok.md");
    assert_eq!(notes[0]["alternate"], "ok.md");
    assert_eq!(notes[1]["path"], "limit.md");

    let run = check_list(
        &project,
        &["--output-format", "sarif", "--files-from", "-"],
        b"ok.md\n./ok.md",
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    let report = run.report();
    let invocation = &report["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], true);
    let note = &invocation["toolExecutionNotifications"][0];
    assert_eq!(note["descriptor"]["id"], "redundant_path");
    assert_eq!(note["properties"]["alternate"], "./ok.md");
}

#[cfg(unix)]
#[test]
fn files_from_keeps_distinct_symlink_overrides() {
    let project = line_limit_project();
    for name in ["strict.md", "relaxed.md"] {
        std::os::unix::fs::symlink("limit.md", project.0.path().join(name)).unwrap();
    }
    project.write(
        "omnicaliber.json",
        common::only(json!({
            "rules": {"omnicaliber/max-lines": {"severity": "error", "options": {"max": 1}}},
            "overrides": [{"files": ["relaxed.md"], "rules": {
                "omnicaliber/max-lines": {"options": {"max": 2}}
            }}]
        }))
        .to_string(),
    );
    let run = check_list(
        &project,
        &["--output-format", "json", "--files-from", "-"],
        b"relaxed.md\nstrict.md",
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.report()["command"]["notifications"], json!([]));
    assert_eq!(run.report()["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(run.findings().len(), 1);
    assert!(run.findings()[0].starts_with("strict.md:"));
}

#[test]
fn files_from_keeps_one_comparison_across_a_large_list() {
    let project = Project::example();
    // Exceed typical argument limits without creating thousands of fixtures.
    let padding = format!("{}.md", "x".repeat(190));
    project.write(&padding, "ok");
    let repeated = format!("{padding}\n").repeat(22_000);
    project.write("paths", format!("ci/a.yml\n{repeated}ci/c.yml"));
    let run = check_list(
        &project,
        &["--output-format", "json", "--files-from", "paths"],
        b"",
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.findings(), [format!("ci/c.yml: {MISMATCH}")]);
    assert_eq!(run.report()["file_sets"].as_array().unwrap().len(), 1);
}

#[test]
fn files_from_checks_hidden_files_and_keeps_findings_on_read_errors() {
    let project = Project(tempfile::tempdir().unwrap());
    project.write(
        "omnicaliber.json",
        common::only(json!({
            "exclude": ["copy/.settings"],
            "rules": {"omnicaliber/max-lines": {"severity": "error", "options": {"max": 1}}}
        }))
        .to_string(),
    );
    project.write("copy/ok.md", "ok\n");
    project.write("copy/.settings", "first\nsecond\n");
    let args = ["--format", "text", "--files-from", "-"];
    let list = b"copy/ok.md\r\ncopy/.settings\r\n";
    let run = check_list(&project, &args, list);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.stdout.matches("omnicaliber/max-lines").count(), 1);
    assert!(run.stdout.contains(".settings"));
    let excluded = check_list(&project, &["--force-exclude", "--files-from", "-"], list);
    assert_eq!(excluded.code, Some(0), "{}", excluded.stderr);
    assert!(excluded.stderr.contains("skipped 1 named file"));
    let missing = check_list(&project, &args, b"copy/.settings\ncopy/*.md");
    assert_eq!(missing.code, Some(2), "{}", missing.stderr);
    assert!(missing.stderr.contains("copy/*.md"), "{}", missing.stderr);
    assert!(missing.stdout.contains("omnicaliber/max-lines"));
    #[cfg(unix)]
    {
        project.write("a\nb", "first\nsecond\n");
        let run = check_list(
            &project,
            &["--null", "--format", "text", "--files-from", "-"],
            b"a\nb\0",
        );
        assert_eq!(run.code, Some(1), "{}", run.stderr);
        assert!(run.stdout.contains("omnicaliber/max-lines"));
    }
}

#[test]
fn files_from_rejects_invalid_lists_and_conflicting_inputs() {
    let project = Project(tempfile::tempdir().unwrap());
    for (list, message) in [
        (&b""[..], "empty file list"),
        (b"\n", "entry 1"),
        (b"-", "entry 1"),
        (b".", "regular file"),
        (b"\xff", "--files-from"),
        (b"x\0y", "entry 1"),
    ] {
        let run = check_list(&project, &["--files-from", "-"], list);
        assert_eq!(run.code, Some(2));
        assert!(run.stderr.contains(message), "{}", run.stderr);
    }
    for args in [
        &["--files-from", "-", "-"][..],
        &["--watch", "--files-from", "-"],
        &["--files-from", "missing"],
        &["--null", "stdin"],
    ] {
        let run = check_list(&project, args, b"stdin");
        assert_eq!(run.code, Some(2), "{args:?}");
        assert!(run.stderr.contains(args[0]), "{}", run.stderr);
    }
}

#[test]
fn suite_explains_extensionless_paths_outside_the_selected_sets() {
    let path = "content/extras/.htaccess";
    let rule = "project/check";
    let project = Project::with_worker(
        &["source"],
        &[path],
        "
if r['operation'] == 'collect':
    fact = {'value': 1, 'location': {'kind': 'source', 'span': {'start': 0, 'end': 4}}}
    result = {'facts': [fact] if r['source'].startswith('Deny') else []}
else:
    result = {'findings': [{'message': 'found', 'primary': {'kind': 'file', 'path': f['path']}}
        for f in r['sets']['all']['files'] if f['facts']]}
",
    );
    let suite = json!({"config": "omnicaliber.json", "cases": [{
        "name": "clean", "rule": rule, "files": [{"path": path, "text": "Allow from all"}]
    }, {
        "name": "dotfile", "rule": rule, "files": [{"path": path, "text": "Deny from all"}],
        "expect": [{"finding": rule, "path": path, "whole_file": true, "message": "found"}]
    }]});
    project.write("cases.json", suite.to_string());
    let run = || project.invoke_with_timeout(&["plugin", "test-suite", "cases.json"]);
    let matched = run();
    assert_eq!(
        matched.code,
        Some(0),
        "{} {}",
        matched.stdout,
        matched.stderr
    );

    for key in ["files", "optional_files"] {
        project.configure(&json!({rule: {"sets": {"all": {key: ["content/extras/llms.txt"]}}}}));
        let unmatched = run();
        let output = format!("{} {}", unmatched.stdout, unmatched.stderr);
        assert_eq!(unmatched.code, Some(1), "{output}");
        for detail in [
            path,
            "outside the selected file sets",
            "fixture path",
            "set pattern",
        ] {
            assert!(output.contains(detail), "{output}");
        }
        assert!(!output.contains("--format"), "{output}");
        if key == "files" {
            assert!(
                output.contains(r#"set all: "content/extras/llms.txt" matches no file"#),
                "{output}"
            );
        } else {
            assert!(output.contains("this run has none of them"), "{output}");
            assert!(!output.contains("matches no file"), "{output}");
        }
    }
}

#[test]
fn suite_preserves_spaces_in_a_primary_prose_fact() {
    let project = Project::with_worker(
        &["prose"],
        &["*.py"],
        "
if r['operation'] == 'collect':
    at = r['prose']['text'].find('later phase')
    span = {'start': at, 'end': at + len('later phase')}
    fact = {'value': 1, 'location': {'kind': 'prose', 'span': span}}
    result = {'facts': [fact] if at >= 0 else []}
else:
    result = {'findings': [{'message': 'avoid', 'primary':
        {'kind': 'fact', 'set': 'all', 'path': f['path'], 'index': 0}}
        for f in r['sets']['all']['files'] if f['facts']]}
",
    );
    let rule = "project/check";
    let suite = json!({"config": "omnicaliber.json", "cases": [
        {"name": "clean", "rule": rule, "files": [{"path": "a.py", "text": "# later"}]},
        {"name": "wrapped", "rule": rule, "files": [{"path": "a.py", "text": "# later\n# phase"}],
         "expect": [{"finding": rule, "path": "a.py", "substring": "later phase"}]}
    ]});
    project.write("cases.json", suite.to_string());
    let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
    assert_eq!(run.code, Some(0), "{} {}", run.stdout, run.stderr);
}

#[test]
fn inline_sets_ignore_disk_and_match_the_primary_path_in_a_shared_suite() {
    let project = Project::example();
    project.configure_all(&json!({
        "rules": {
            ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}},
            "omnicaliber/no-em-dash": {}
        },
        "overrides": [{"files": ["off/**"], "rules": {"omnicaliber/no-em-dash": {"enabled": false}}}]
    }));
    fs::remove_dir_all(project.0.path().join("ci")).unwrap();
    let file = |path: &str, version: &str| json!({"path": path, "text": workflow(&format!("actions/checkout@{version}"))});
    let files = json!([file("ci/x.yml", "v5"), file("ci/y.yml", "v4")]);
    let mut suite = json!({"config": "omnicaliber.json", "cases": [
        {"name": "consistent", "rule": ACTIONS, "files": [file("ci/x.yml", "v5")], "expect": []},
        {"name": "second", "rule": ACTIONS, "files": files, "expect": [
            {"finding": ACTIONS, "path": "ci/y.yml", "substring": "actions/checkout"}]},
        {"name": "quiet", "rule": "omnicaliber/no-em-dash", "text": "clean", "path": "a.md", "expect": []}
    ]});
    let run = |suite: &Value| {
        project.write("cases.json", suite.to_string());
        project.invoke(&["plugin", "test-suite", "cases.json"])
    };
    let clean = run(&suite);
    assert_eq!(clean.code, Some(0), "{} {}", clean.stdout, clean.stderr);
    assert!(!project.0.path().join("ci").exists());
    project.write("ci/other.yml", workflow("broken"));
    project.write("ci/y.yml", workflow("actions/checkout@v5"));
    let again = run(&suite);
    assert_eq!(again.code, Some(0), "{} {}", again.stdout, again.stderr);
    let mut related = suite.clone();
    related["cases"][1]["expect"][0]["substring"] = json!("checkout@v5");
    let mismatch = run(&related);
    assert_eq!(mismatch.code, Some(1), "{}", mismatch.stdout);
    assert!(
        mismatch.stdout.contains("missing [ci/y.yml"),
        "{}",
        mismatch.stdout
    );
    suite["cases"][1]["expect"][0]["path"] = json!("ci/x.yml");
    suite["cases"][2]["path"] = json!("off/a.md");
    let failed = run(&suite);
    assert_eq!(failed.code, Some(1), "{}", failed.stderr);
    for message in [
        "missing [ci/x.yml",
        "unexpected [ci/y.yml",
        "FAIL omnicaliber/no-em-dash :: quiet",
    ] {
        assert!(failed.stdout.contains(message), "{}", failed.stdout);
    }
}

#[cfg(unix)]
#[test]
fn inline_members_stay_distinct_across_directory_symlinks() {
    let project = Project::example();
    project.configure(&json!({ACTIONS: {"sets": {"workflows": {"files": ["*/a.yml"]}}}}));
    let first = json!({"path": "alias/a.yml", "text": workflow("actions/checkout@v5")});
    let second = json!({"path": "ci/a.yml", "text": workflow("actions/checkout@v4")});
    let suite = json!({"config": "omnicaliber.json", "cases": [
        {"name": "quiet", "rule": ACTIONS, "files": [first], "expect": []},
        {"name": "distinct", "rule": ACTIONS, "files": [first, second], "expect": [
            {"finding": ACTIONS, "path": "ci/a.yml", "substring": "checkout@v4"}]}
    ]});
    project.write("cases.json", suite.to_string());
    let check = || {
        let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
        assert_eq!(run.code, Some(0), "{} {}", run.stdout, run.stderr);
    };
    check();
    std::os::unix::fs::symlink("ci", project.0.path().join("alias")).unwrap();
    check();
}

#[test]
fn configured_matches_keep_command_spelling_and_resolution_without_source() {
    let project = Project::with_worker(
        &["references"],
        &["guide.md"],
        r"
if r['operation'] == 'collect':
    assert 'source' not in r
    refs = r['references']
    assert refs['origin'] == {'project': 'p', 'revision': 'work', 'path': r['path']}
    local, installed, missing = refs['matches']
    assert [m['reference_type'] for m in refs['matches']] == ['checkout', 'installed', 'installed']
    assert local['spelling'] == './skills/example/SKILL.md'
    assert installed['spelling'] == '$HOME/.agents/skills/example/SKILL.md'
    start = len('Café\n```sh\ncat ./skills/example/SKILL.md\ncat '.encode())
    assert installed['span'] == {'start': start, 'end': start + len(installed['spelling'])}
    assert installed['id'] == local['id'] == 'skills/example/SKILL.md'
    path_start = start + len('$HOME/.agents/')
    assert installed['id_span'] == {'start': path_start, 'end': path_start + len(installed['id'])}
    assert local['resolution'] == installed['resolution'] == {
        'kind': 'resolved', 'target': {'project': 'p', 'revision': 'work', 'path': 'skills/example/SKILL.md'}}
    assert missing['resolution']['kind'] == 'missing'
    result = {'facts': [{'value': installed['spelling'], 'location': {'kind': 'source', 'span': installed['span']}}]}
else:
    file, = r['sets']['all']['files']
    result = {'findings': [{'primary': {'kind': 'fact', 'set': 'all', 'path': file['path'], 'index': 0},
                            'message': 'check installation of ' + file['facts'][0]}]}
",
    );
    project.write("guide.md", "Café\n```sh\ncat ./skills/example/SKILL.md\ncat $HOME/.agents/skills/example/SKILL.md\ncat $HOME/.agents/skills/absent/SKILL.md\n```\n[link](other)\n");
    project.write("skills/example/SKILL.md", "Example");
    project.write("inventory.json", json!({
        "projects": [{"name":"p", "root":".", "revision":"work"}],
        "reference_types": [
            {"name":"installed","paths_from":"project","code_blocks":true,
             "references":r"\$HOME/\.agents/(?P<id>skills/\w+/SKILL\.md)"},
            {"name":"checkout","paths_from":"project","code_blocks":true,
             "references":r"\./(?P<id>skills/\w+/SKILL\.md)"},
            {"name":"ignored","paths_from":"project","documents":["other.md"],"code_blocks":true,
             "references":r"(?P<id>skills/\w+/SKILL\.md)"}
        ]
    }).to_string());
    let run = project.json(&["--project", "inventory.json", "guide.md"]);
    assert_eq!(run.code, Some(1), "{} {}", run.stdout, run.stderr);
    assert_eq!(
        run.findings(),
        ["guide.md: check installation of $HOME/.agents/skills/example/SKILL.md"]
    );
    let no_inventory = project.json(&["guide.md"]);
    assert_eq!(no_inventory.code, Some(2));
    assert!(
        no_inventory
            .failures()
            .join(" ")
            .contains("project inventory")
    );
}

#[test]
fn unavailable_references_keep_other_facts_and_fail_the_set() {
    let project = Project::with_worker(
        &["references"],
        &["guide.md"],
        r"
if r['operation'] == 'collect':
    good, unknown = r['references']['matches']
    assert unknown['resolution']['kind'] == 'unavailable'
    result = {'facts': [{'value': good['resolution']['kind']}]}
else:
    assert not r['sets']['all']['complete']
    file, = r['sets']['all']['files']
    result = {'findings': [{'primary': {'kind': 'fact', 'set': 'all', 'path': file['path'], 'index': 0},
                            'message': file['facts'][0], 'requires_complete': []}]}
",
    );
    project.write("guide.md", "p:guide.md other:target.md");
    project.write(
        "inventory.json",
        json!({
            "projects": [{"name":"p", "root":".", "revision":"work"}],
            "reference_types": [{"name":"path","paths_from":"project",
                "references":r"(?P<project>\w+):(?P<id>\w+\.md)"}]
        })
        .to_string(),
    );
    let run = project.json(&["--project", "inventory.json", "guide.md"]);
    assert_eq!(run.code, Some(2), "{}", run.stdout);
    assert_eq!(run.findings(), ["guide.md: resolved"]);
    assert!(run.failures().join(" ").contains("absent or incomplete"));
}

#[test]
fn reference_sets_keep_ties_in_declaration_order_and_recheck_targets() {
    let project = Project::with_worker(
        &["references"],
        &["*.mdx"],
        r"
if r['operation'] == 'collect':
    matches = r['references']['matches']
    if r['path'] == 'empty.mdx':
        assert matches == []
        result = {'facts': []}
    else:
        assert [m['reference_type'] for m in matches] == ['z', 'a'] * 3
        source = 'Café ID-1,ID-1,\n\n{/* ID-1, */}\n'.encode()
        for m in matches:
            whole, capture = m['span'], m['id_span']
            assert source[whole['start']:whole['end']] == m['spelling'].encode() == b'ID-1,'
            assert source[capture['start']:capture['end']] == m['id'].encode() == b'1'
            assert capture['start'] == whole['start'] + 3
        assert matches[0]['span'] == {'start': 6, 'end': 11}
        assert matches[2]['span']['start'] == matches[0]['span']['end']
        assert matches[4]['span']['start'] == source.rindex(b'ID-1,')
        result = {'facts': [{'value': matches[0]['resolution']['kind']}]}
else:
    result = {'findings': [{'primary': {'kind': 'file', 'path': 'guide.mdx'},
                            'message': r['sets']['all']['files'][1]['facts'][0]}]}
",
    );
    project.write("guide.mdx", "Café ID-1,ID-1,\n\n{/* ID-1, */}\n");
    project.write("empty.mdx", "ID-, skip");
    let pattern = |name: &str| {
        json!({
            "name": name, "references": "ID-(?P<id>[0-9]*),|skip",
            "definitions": r"^record-(?P<id>[0-9]+)-.*\.txt$"
        })
    };
    project.write(
        "inventory.json",
        json!({
            "projects": [{"name":"p", "root":".", "revision":"work"}],
            "reference_types": [pattern("z"), pattern("a")]
        })
        .to_string(),
    );
    let check = |kind: &str| {
        let run = project.json(&["--project", "inventory.json", "guide.mdx"]);
        assert_eq!(run.code, Some(1), "{} {}", run.stdout, run.stderr);
        assert_eq!(run.findings(), [format!("guide.mdx: {kind}")]);
    };
    check("missing");
    project.write("record-1-a.txt", "First");
    check("resolved");
    project.write("record-1-b.txt", "Second");
    check("ambiguous");
}

#[test]
fn repeated_ambiguous_matches_fail_before_sending_an_oversized_input() {
    let project = Project::with_worker(
        &["references"],
        &["guide.md"],
        "result = {'facts': []} if r['operation'] == 'collect' else {'findings': []}",
    );
    project.write("guide.md", "ID-1 ".repeat(2_000));
    for n in 0..100 {
        project.write(&format!("record-1-{n}.txt"), "");
    }
    project.write(
        "inventory.json",
        json!({
            "projects": [{"name":"p", "root":".", "revision":"work"}],
            "reference_types": [{"name":"record","references":"ID-(?P<id>[0-9]+)",
                "definitions":r"^record-(?P<id>[0-9]+)-.*\.txt$"}]
        })
        .to_string(),
    );
    let run = project.json(&["--project", "inventory.json", "guide.md"]);
    assert_eq!(run.code, Some(2), "{}", run.stdout);
    assert!(
        run.failures()
            .join(" ")
            .contains("references input exceeds 8 MiB")
    );
}

#[test]
fn whole_file_matches_only_the_primary_member() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        "
if r['operation'] == 'collect':
    result = {'facts': []}
else:
    files = r['sets']['all']['files']
    places = [{'kind': 'file', 'path': f['path']} for f in files]
    found = {'message': 'duplicate', 'primary': places[0], 'related': places[1:2]}
    result = {'findings': [found] if len(files) > 1 else []}
",
    );
    project.write("a.md", "same");
    project.write("b.md", "same");
    let file = |path: &str| json!({"path": path, "text": "same"});
    let files = json!([file("a.md"), file("b.md"), file("c.md")]);
    let inline = |name: &str, path: &str| {
        json!({
            "rule": "project/check", "name": name, "files": files,
            "expect": [{"finding": "project/check", "path": path, "whole_file": true}]
        })
    };
    let checkout = |path: &str| {
        json!({
            "rule": "project/check", "name": path, "path": path, "text": "same",
            "expect": [{"finding": "project/check", "whole_file": true}]
        })
    };
    project.write(
        "cases.json",
        json!({"config": "omnicaliber.json", "cases": [
            {"rule": "project/check", "name": "quiet", "files": [file("a.md")]},
            inline("primary", "a.md"), inline("related", "b.md"), inline("other", "c.md"),
            checkout("a.md"), checkout("b.md")
        ]})
        .to_string(),
    );
    let run = project.invoke(&["plugin", "test-suite", "cases.json"]);
    assert_eq!(run.code, Some(1), "{} {}", run.stderr, run.stdout);
    for expected in [
        "ok project/check :: primary",
        "FAIL project/check :: related",
        "FAIL project/check :: other",
        "ok project/check :: a.md",
        "FAIL project/check :: b.md",
        "missing [b.md: project/check (whole file)]",
        "unexpected [a.md: project/check (whole file)]",
    ] {
        assert!(run.stdout.contains(expected), "{expected}: {}", run.stdout);
    }
}

#[test]
fn suites_require_one_worker_error_from_comparison() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        r"
reason = 'unknown route mapping'
if r['operation'] == 'collect':
    mode = r['source'].strip()
    result = {'facts': [{'value': mode, 'location': {'kind':'source','span':{'start':0,'end':1}}}]}
    if mode == 'collect':
        result['errors'] = [reason]
else:
    mode = r['sets']['all']['files'][0]['facts'][0]
    result = {'findings': []}
    if mode == 'compare':
        result['errors'] = [reason]
    elif mode == 'two':
        result['errors'] = [reason, 'second error']
    elif mode == 'invalid':
        result['targets_examined'] = -1
",
    );
    let stop = json!({"rule":"project/check","status":"incomplete","reason_contains":"unknown route mapping"});
    let run = |mode: &str, expected: &Value| {
        project.write("cases.json", json!({"config":"omnicaliber.json","cases":[
            {"name":"control","rule":"project/check","files":[{"path":"a.md","text":"clean"}]},
            {"name":"mapping","rule":"project/check","files":[{"path":"a.md","text":mode}],"stop":expected}
        ]}).to_string());
        project.invoke_with_timeout(&["plugin", "test-suite", "cases.json", "--case", "mapping"])
    };
    let matched = run("compare", &stop);
    assert_eq!(
        matched.code,
        Some(0),
        "{} {}",
        matched.stdout,
        matched.stderr
    );
    assert!(matched.stdout.contains("expected stop"));
    assert!(matched.stdout.contains("unknown route mapping"));
    project.write("a.md", "compare");
    let check = project.invoke_with_timeout(&["check", "--output-format", "json", "a.md"]);
    assert_eq!(check.code, Some(2));
    assert_eq!(check.failures(), ["unknown route mapping"]);
    assert_eq!(run("clean", &stop).code, Some(1));
    let two = run("two", &stop);
    assert_eq!(two.code, Some(1));
    for reason in ["unknown route mapping", "second error"] {
        assert!(
            two.stdout.contains(&format!(
                "actual project/check Incomplete comparison with reason {reason:?}"
            )),
            "{}",
            two.stdout
        );
    }
    let collection = run("collect", &stop);
    assert_eq!(collection.code, Some(1));
    assert!(collection.stdout.contains("Incomplete set all member a.md"));
    let mut changed = stop.clone();
    changed["reason_contains"] = json!("other");
    let wrong = run("compare", &changed);
    assert_eq!(wrong.code, Some(1));
    assert!(
        wrong
            .stdout
            .contains("Incomplete comparison with reason \"unknown route mapping\"")
    );
    changed["reason_contains"] = json!("targets_examined");
    assert_eq!(run("invalid", &changed).code, Some(1));
    let mut member = stop.clone();
    member["set"] = json!("all");
    assert_eq!(run("compare", &member).code, Some(2));
    member["member"] = json!("a.md");
    assert_eq!(run("compare", &member).code, Some(1));
    assert_eq!(run("collect", &member).code, Some(0));
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    manifest["command"] = json!(["./unknown route mapping"]);
    project.write("project.json", manifest.to_string());
    let startup = run("compare", &stop);
    assert_eq!(
        startup.code,
        Some(1),
        "{} {}",
        startup.stdout,
        startup.stderr
    );
}

#[test]
fn suites_require_one_incomplete_member_and_report_withheld_findings() {
    let project = Project::example();
    let invoke = |args: &[&str]| project.invoke_with_timeout(args);
    let stop = json!({"rule":ACTIONS,"status":"incomplete","set":"workflows","member":"ci/d.yml","reason_contains":"has no version"});
    let file = |path: &str, uses: &str| json!({"path":path,"text":workflow(uses)});
    let a = file("ci/a.yml", "actions/checkout@v5");
    let b = file("ci/b.yml", "actions/checkout@v4");
    let broken = file("ci/d.yml", "broken");
    let cases = json!([
        {"name":"control","rule":ACTIONS,"files":[a]},
        {"name":"malformed","rule":ACTIONS,"files":[a,b,broken],"stop":stop}
    ]);
    let run = |cases: &Value| {
        project.write(
            "cases.json",
            json!({"config":"omnicaliber.json","cases":cases}).to_string(),
        );
        invoke(&["plugin", "test-suite", "cases.json"])
    };
    let outcome = run(&cases);
    assert_eq!(
        outcome.code,
        Some(0),
        "{} {}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("1 finding withheld"),
        "{}",
        outcome.stdout
    );
    let actual = |path: &str| {
        format!(
            r#"actual {ACTIONS} Incomplete set workflows member {path} with reason "'broken' has no version""#
        )
    };
    for (key, value) in [
        ("set", "registry"),
        ("member", "ci/b.yml"),
        ("reason_contains", "other"),
    ] {
        let mut wrong = cases.clone();
        wrong[1]["stop"][key] = json!(value);
        let outcome = run(&wrong);
        assert_eq!(outcome.code, Some(1));
        let output = outcome.stdout;
        assert!(output.contains(&actual("ci/d.yml")), "{output}");
        assert!(output.contains("run completion: Partial"), "{output}");
        if key == "reason_contains" {
            assert!(output.contains(r#"reason containing "other""#), "{output}");
        }
    }
    let mut changed = cases.clone();
    changed[1]["files"][2]["path"] = json!("./ci/d.yml");
    changed[1]["stop"]["member"] = json!("./ci/d.yml");
    assert_eq!(run(&changed).code, Some(0));
    changed[1]["files"] = json!([a, broken, file("ci/e.yml", "broken")]);
    let multiple = run(&changed);
    assert_eq!(multiple.code, Some(1));
    for path in ["ci/d.yml", "ci/e.yml"] {
        assert!(
            multiple.stdout.contains(&actual(path)),
            "{}",
            multiple.stdout
        );
    }
    changed[1]["files"] = json!([a, file("ci/d.yml", "broken\n      - uses: another")]);
    assert_eq!(run(&changed).code, Some(1));
    changed[1]["files"] = json!([a, file("ci/d.yml", "actions/checkout@v5")]);
    assert_eq!(run(&changed).code, Some(1));
    changed[1]["stop"]["rule"] = json!("team/other");
    assert_eq!(run(&changed).code, Some(2));
    assert_eq!(run(&json!([cases[1]])).code, Some(2));
    project.write(
        "suite.json",
        json!({"config":"omnicaliber.json","cases":[
            {"name":"project","path":"ci/d.yml","text":workflow("broken"),"stop":stop}
        ]})
        .to_string(),
    );
    let outcome = invoke(&["test", "suite.json"]);
    assert_eq!(
        outcome.code,
        Some(0),
        "{} {}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains("1 finding withheld"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn project_policy_reports_the_invalid_stop_field() {
    let project = Project::example();
    let stop =
        json!({"rule":"omnicaliber/name-sets","status":"incomplete","reason_contains":"missing"});
    let mut invalid = stop.clone();
    invalid["path"] = json!("config.ts");
    let run = |check: Value, assertion: Value| {
        let suite = json!({"config":"omnicaliber.json","cases":[
            {"name":"first","path":"a.ts","text":"","stop":stop},
            {"name":"missing selector","check":check,"files":[
                {"path":"config.ts","text":""},{"path":"other.ts","text":""}
            ],"stop":assertion}
        ]});
        project.write("suite.json", suite.to_string());
        let result = project.invoke_with_timeout(&["test", "suite.json"]);
        assert_eq!(result.code, Some(2), "{}", result.stderr);
        assert!(
            result.stderr.contains("missing selector"),
            "{}",
            result.stderr
        );
        result.stderr
    };
    for (assertion, field) in [
        (invalid.clone(), "cases[1].stop.path"),
        (json!([stop, invalid]), "cases[1].stop[1].path"),
    ] {
        let error = run(json!(["config.ts"]), assertion);
        assert!(error.contains(field), "{error}");
        assert!(error.contains("unknown field `path`"), "{error}");
        assert!(!error.contains("untagged enum"), "{error}");
    }
    let error = run(json!(["config.ts", "other.ts"]), stop.clone());
    assert!(error.contains("stop requires one checked path"), "{error}");
}

#[test]
fn project_policy_matches_each_member_in_one_collection_summary() {
    let project = Project::example();
    let file = |path: &str| json!({"path":path,"text":workflow("broken")});
    let stop = |path: &str| json!({"rule":ACTIONS,"status":"incomplete","set":"workflows","member":path,"reason_contains":"has no version"});
    project.write(
        "suite.json",
        json!({"config":"omnicaliber.json","cases":[
            {"name":"two members","check":["ci/d.yml"],"files":[file("ci/d.yml"),file("ci/e.yml")],
             "stop":[stop("ci/e.yml"),stop("ci/d.yml")]}
        ]})
        .to_string(),
    );
    let outcome = project.invoke_with_timeout(&["test", "suite.json"]);
    assert_eq!(outcome.code, Some(0), "{}", outcome.stderr);
}

#[test]
fn project_policy_preserves_separate_errors_on_one_member() {
    let project = Project::example();
    let stop = |reason: &str| json!({"rule":ACTIONS,"status":"incomplete","set":"workflows","member":"ci/d.yml","reason_contains":reason});
    let run = |second: &str| {
        project.write("suite.json", json!({"config":"omnicaliber.json","cases":[
            {"name":"two errors","path":"ci/d.yml","text":workflow("broken\n      - uses: another"),
             "stop":[stop("'another' has no version"),stop(second)]}
        ]}).to_string());
        project.invoke_with_timeout(&["test", "suite.json"])
    };
    let matched = run("'broken' has no version");
    assert_eq!(matched.code, Some(0), "{}", matched.stderr);
    assert_eq!(run("'another' has no version").code, Some(2));
}

const PINS: [&str; 4] = [
    ".github/workflows/test.yml",
    "Dockerfile",
    "service.pin",
    "uv.lock",
];

fn moto() -> Project {
    let project = Project::with_worker(
        &["source"],
        &PINS,
        r"
if r['operation'] == 'collect':
    pin = r['source'].split()[-1]
    start = r['source'].index(pin)
    result = {'facts': [{'value': pin, 'location': {'kind': 'source', 'span': {'start': start, 'end': start+len(pin)}}}]}
else:
    if pathlib.Path('starts').exists():
        with open('starts', 'a') as log:
            print('compare', file=log)
    files = r['sets']['all']['files']
    def ref(f):
        return {'kind': 'fact', 'set': 'all', 'path': f['path'], 'index': 0}
    result = {'findings': [{'message': 'Moto pins differ', 'primary': ref(files[0]),
        'related': [ref(f)]} for f in files[1:] if f['facts'] and files[0]['facts'] and
        f['facts'][0] != files[0]['facts'][0]][:1]}
result['dependencies'] = {'values': {}}
",
    );
    for name in PINS {
        project.write(name, "moto: 5.2.7\n");
    }
    project
}

#[test]
fn hook_selects_a_full_comparison_from_any_pin() {
    let project = moto();
    for name in PINS {
        let args = ["--pre-commit", "--force-exclude", "--", name];
        let clean = project.json(&args);
        assert_eq!(clean.code, Some(0), "{} {}", clean.stdout, clean.stderr);
        project.write(name, "moto: 5.2.4\n");
        let run = project.json(&args);
        assert_eq!(run.code, Some(1), "{} {}", run.stdout, run.stderr);
        assert_eq!(run.findings(), [format!("{}: Moto pins differ", PINS[0])]);
        assert_eq!(
            run.report()["file_sets"][0]["sets"]["all"]["members"]
                .as_array()
                .unwrap()
                .len(),
            PINS.len()
        );
        project.write(name, "moto: 5.2.7\n");
        let clean = project.json(&args);
        assert_eq!(clean.code, Some(0), "{} {}", clean.stdout, clean.stderr);
    }
}

fn overlapping_pins() -> Project {
    let project = moto();
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    manifest["rules"]["check"]["sets"]["locks"] = json!({"requires": ["source"]});
    project.write("project.json", manifest.to_string());
    project.configure_all(&json!({
        "exclude": ["ignored.md", "uv.lock"],
        "rules": {"project/check": {"sets": {
            "all": {"files": PINS},
            "locks": {"files": ["uv.lock"]}
        }}}
    }));
    let worker = fs::read_to_string(project.0.path().join("worker.py")).unwrap();
    project.write(
        "worker.py",
        format!("with open('starts', 'a') as log: print('start', file=log)\n{worker}"),
    );
    project
}

#[test]
fn hook_compares_overlapping_sets_once_and_skips_unrelated_inputs() {
    let project = overlapping_pins();
    project.write("ignored.md", [0xff]);
    project.write("opaque.bin", [0xff]);
    let idle = project.json(&[
        "--pre-commit",
        "--force-exclude",
        "--",
        "ignored.md",
        "opaque.bin",
    ]);
    assert_eq!(idle.code, Some(0), "{} {}", idle.stdout, idle.stderr);
    assert!(!project.0.path().join("starts").exists());

    project.write("uv.lock", "moto: 5.2.4\n");
    let args = [
        "--pre-commit",
        "--force-exclude",
        "--",
        "uv.lock",
        "Dockerfile",
    ];
    let conflict = project.json(&args);
    assert_eq!(
        conflict.code,
        Some(1),
        "{} {}",
        conflict.stdout,
        conflict.stderr
    );
    assert_eq!(
        conflict.findings(),
        [format!("{}: Moto pins differ", PINS[0])]
    );
    let events = fs::read_to_string(project.0.path().join("starts")).unwrap();
    assert_eq!(events.lines().filter(|line| *line == "compare").count(), 1);
    let report = conflict.report();
    let records = report["file_sets"].as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0]["sets"]["locks"]["members"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    project.write("service.pin", [0xff]);
    let incomplete = project.json(&args);
    assert_eq!(
        incomplete.code,
        Some(2),
        "{} {}",
        incomplete.stdout,
        incomplete.stderr
    );
    assert_eq!(
        incomplete.report()["file_sets"][0]["sets"]["all"]["complete"],
        false
    );
    assert!(incomplete.stdout.contains("service.pin"));
}

#[cfg(unix)]
fn hook_commands(scratch: &Path) -> impl Fn(&Path, &str, &[&str], i32) -> String + '_ {
    use std::env;
    let system = env::var_os("OMNICALIBER_TEST_INSTALLER").is_none();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    move |dir: &Path, program: &str, args: &[&str], code: i32| {
        let mut command = tokio::process::Command::new(program);
        command
            .current_dir(dir)
            .args(args)
            .env("PRE_COMMIT_HOME", scratch.join("cache"))
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE");
        if system {
            let bin = Path::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .parent()
                .unwrap();
            let path = env::var_os("PATH").unwrap();
            command.env(
                "PATH",
                env::join_paths(std::iter::once(bin.to_owned()).chain(env::split_paths(&path)))
                    .unwrap(),
            );
        }
        let output = runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(120),
                command.kill_on_drop(true).output(),
            )
            .await
            .expect("hook fixture timed out")
            .unwrap()
        });
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.status.code(),
            Some(code),
            "{program} {args:?}: {text}"
        );
        text
    }
}

#[cfg(unix)]
fn configure_hook(
    project: &Project,
    scratch: &Path,
    run: &impl Fn(&Path, &str, &[&str], i32) -> String,
) {
    let installer = std::env::var_os("OMNICALIBER_TEST_INSTALLER");
    let hook = installer.as_ref().map_or_else(
        || {
            let dir = scratch.join("hook");
            fs::create_dir(&dir).unwrap();
            fs::write(
                dir.join(".pre-commit-hooks.yaml"),
                include_str!("../../.pre-commit-hooks.yaml"),
            )
            .unwrap();
            commit_fixture(&dir, run);
            dir
        },
        |path| Path::new(path).canonicalize().unwrap(),
    );
    let rev = run(&hook, "git", &["rev-parse", "HEAD"], 0);
    project.write(
        ".pre-commit-config.yaml",
        json!({"repos": [{
            "repo": hook, "rev": rev.trim(), "hooks": [{"id": "omnicaliber"}]
        }]})
        .to_string(),
    );
    project.write(".gitignore", "starts\n.omnicaliber-cache/\n");
}

#[cfg(unix)]
fn commit_fixture(dir: &Path, run: &impl Fn(&Path, &str, &[&str], i32) -> String) {
    run(dir, "git", &["init", "-q"], 0);
    run(dir, "git", &["add", "."], 0);
    run(
        dir,
        "git",
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "-qm",
            "fixture",
        ],
        0,
    );
}

#[cfg(unix)]
#[test]
#[ignore = "requires git and pre-commit on PATH"]
fn staged_override_inventory_through_pre_commit() {
    let project = Project(tempfile::tempdir().unwrap());
    let root = project.0.path();
    let scratch = tempfile::tempdir().unwrap();
    let run = hook_commands(scratch.path());
    configure_hook(&project, scratch.path(), &run);
    let path = root.join(".pre-commit-config.yaml");
    let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["repos"][0]["hooks"][0]["args"] = json!(["--error-on", "unmatched-override", "--"]);
    fs::write(path, config.to_string()).unwrap();
    project.write("omnicaliber.json5", "{rules: {}, overrides: [{files: ['docs/*.md'], rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}]}");
    project.write("docs/old.md", "a—b");
    project.write("readme.md", "old");
    commit_fixture(root, &run);
    project.write("readme.md", "new");
    run(root, "git", &["add", "readme.md"], 0);
    let hook = |code| {
        run(
            root,
            "pre-commit",
            &["run", "omnicaliber", "--color=never"],
            code,
        )
    };
    assert!(hook(0).contains("Passed"));
    run(root, "git", &["rm", "docs/old.md"], 0);
    let output = hook(1);
    assert!(output.contains("docs/*.md"), "{output}");
}

#[cfg(unix)]
#[test]
#[ignore = "requires git and pre-commit on PATH"]
fn staged_pins_through_pre_commit() {
    use std::os::unix::fs::symlink;
    let project = overlapping_pins();
    let root = project.0.path();
    let scratch = tempfile::tempdir().unwrap();
    let run = hook_commands(scratch.path());
    configure_hook(&project, scratch.path(), &run);
    let commit = |dir: &Path| commit_fixture(dir, &run);
    project.write("good", "moto: 5.2.7\n");
    project.write("bad", "moto: 5.2.4\n");
    let lock = root.join("uv.lock");
    fs::remove_file(&lock).unwrap();
    symlink("good", &lock).unwrap();
    commit(root);
    let stage = |name: &str, expected: &str| {
        run(root, "git", &["add", "--", name], 0);
        let start = Instant::now();
        let text = run(
            root,
            "pre-commit",
            &["run", "omnicaliber", "--color=never"],
            i32::from(expected != "Passed"),
        );
        eprintln!("{name} {expected} {:?}", start.elapsed());
        assert!(text.contains(expected), "{text}");
    };
    for (target, expected) in [
        ("bad", "Moto pins differ"),
        ("./good", "Passed"),
        ("missing", "broken symbolic link"),
    ] {
        fs::remove_file(&lock).unwrap();
        symlink(target, &lock).unwrap();
        stage("uv.lock", expected);
    }
    fs::remove_file(&lock).unwrap();
    let outside = scratch.path().join("outside");
    fs::write(&outside, "moto: 5.2.7\n").unwrap();
    symlink(outside, &lock).unwrap();
    stage("uv.lock", "outside the configuration");
    fs::remove_file(&lock).unwrap();
    project.write("uv.lock", "moto: 5.2.7\n");
    commit(root);
    for name in PINS {
        project.write(name, "moto: 5.2.4\n");
        stage(name, "Moto pins differ");
        project.write(name, "moto: 5.2.7  \n");
        stage(name, "Passed");
        run(
            root,
            "git",
            &["restore", "--staged", "--worktree", "--", name],
            0,
        );
    }
    fs::remove_file(root.join("starts")).unwrap();
    symlink("missing", root.join("other")).unwrap();
    stage("other", "Passed");
    run(root, "git", &["restore", "--staged", "other"], 0);
    for i in 0..5 {
        project.write("edit.foo", i.to_string());
        stage("edit.foo", "Passed");
    }
    assert!(!root.join("starts").exists());

    fs::remove_file(root.join("other")).unwrap();
    project.configure(&json!({"omnicaliber/sync": {"enabled": true}}));
    project.write("a.py", "# omnicaliber-sync: current/b.json#B\nA = 1\n");
    project.write("pins/good.data", r#"{"B":1}"#);
    project.write("pins/bad.data", r#"{"B":2}"#);
    project.write("other/b.json", r#"{"B":3}"#);
    let link = root.join("pins/b.json");
    symlink("good.data", &link).unwrap();
    symlink("pins", root.join("current")).unwrap();
    commit(root);
    fs::remove_file(&link).unwrap();
    symlink("bad.data", &link).unwrap();
    let mismatch = |path: &str, value: u8| {
        let message = format!(
            "a.py:1:3: error: omnicaliber/sync: `A` is 1 here but {value} in `current/b.json#B`"
        );
        stage(path, &message);
        stage(path, &message);
    };
    mismatch("pins/b.json", 2);
    commit(root);
    project.write("pins/good.data", r#"{"B":4}"#);
    stage("pins/good.data", "Passed");
    commit(root);
    project.write("pins/bad.data", r#"{"B":5}"#);
    mismatch("pins/bad.data", 5);
    commit(root);
    fs::remove_file(root.join("current")).unwrap();
    symlink("other", root.join("current")).unwrap();
    mismatch("current", 3);
    commit(root);
    project.write("pins/bad.data", r#"{"B":6}"#);
    stage("pins/bad.data", "Passed");
}

#[test]
fn example_rules_confirm_repairs_from_one_changed_member() {
    for (path, repair) in [
        ("ci/c.yml", workflow("actions/checkout@v5")),
        ("flags.json", r#"{"known":true,"unknown":true}"#.to_owned()),
    ] {
        let project = Project::example();
        if path == "flags.json" {
            project.flags();
        }
        let before = project.run(&["--save-run", "before.run", "."]);
        assert_eq!(before.code, Some(1), "{}", before.stderr);
        project.write(path, repair);
        let after = project.run(&["--save-run", "after.run", path]);
        assert_eq!(after.code, Some(0), "{}", after.stderr);
        let diff = project
            .invoke(&[
                "run-diff",
                "before.run",
                "after.run",
                "--output-format",
                "json",
            ])
            .report();
        assert_eq!(diff["counts"]["resolved"], 1, "{path}: {diff}");
        assert_eq!(diff["counts"]["uncertain"], 0, "{path}: {diff}");
    }
}

#[test]
fn saved_comparison_requires_complete_members_and_stable_implementation() {
    let project = moto();
    project.write("uv.lock", "moto: 5.2.4\n");
    let save = |name: &str, target: &str| {
        let result = project.run(&["--save-run", name, target]);
        assert_ne!(result.code, Some(2), "{}", result.stderr);
        result.code
    };
    assert_eq!(save("before.run", "."), Some(1));
    project.write("uv.lock", "moto: 5.2.7\n");
    assert_eq!(save("after.run", "uv.lock"), Some(0));
    let root = project.0.path();
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(root.join(name)).unwrap()).unwrap()
    };
    let after = read("after.run");
    assert_eq!(after["requested"], json!(["uv.lock"]));
    let script = fs::read_to_string(root.join("worker.py")).unwrap();
    project.write("uv.lock", "moto: 5.2.4\n");
    project.write(
        "worker.py",
        script.replace("if f['facts'] and", "if False and"),
    );

    assert_eq!(save("changed.run", "uv.lock"), Some(0));
    project.write("worker.py", script);
    project.write("uv.lock", "moto: 5.2.7\n");
    project.configure(
        &json!({"project/check":{"sets":{"all":{"files":[PINS[0],PINS[2],PINS[3]],"exclude":["Dockerfile"]}}}}),
    );
    assert_eq!(save("excluded.run", "uv.lock"), Some(0));
    for name in [
        "worker.py",
        "project.json",
        "omnicaliber.json",
        "uv.lock",
        "Dockerfile",
    ] {
        fs::remove_file(root.join(name)).unwrap();
    }
    let diff = |name: &str| {
        project
            .invoke(&["run-diff", "before.run", name, "--output-format", "json"])
            .report()
    };
    let fixed = diff("after.run");
    assert_eq!(fixed["counts"]["resolved"], 1, "{fixed}");
    let excluded = diff("excluded.run");
    assert_eq!(excluded["counts"]["uncertain"], 1);
    assert!(
        excluded.to_string().contains("member removed: Dockerfile"),
        "{excluded}"
    );
    let changed = diff("changed.run");
    assert_eq!(changed["counts"]["uncertain"], 1, "{changed}");
    assert!(changed.to_string().contains("evaluation identity changed"));
    for (pointer, value, reason) in [
        (
            "/comparison/dependencies/values/registry",
            Value::Null,
            "compare dependency unknown",
        ),
        (
            "/sets/all/members/0/collection/dependencies",
            Value::Null,
            "collect dependency declaration missing",
        ),
        (
            "/sets/all/members/0/snapshot/digest",
            json!("wrong"),
            "conflicting snapshot",
        ),
        ("/sets/all/complete", json!(false), "incomplete set"),
        ("/withheld", json!(1), "withheld"),
    ] {
        let mut altered = after.clone();
        let record = &mut altered["file_sets"][0];
        if pointer.ends_with("registry") {
            record["comparison"]["dependencies"]["values"]["registry"] = Value::Null;
        } else {
            *record.pointer_mut(pointer).unwrap() = value;
        }
        project.write("altered.run", altered.to_string());
        let report = diff("altered.run");
        assert_eq!(report["counts"]["uncertain"], 1, "{report}");
        assert!(report.to_string().contains(reason), "{report}");
        let text = project.invoke(&["run-diff", "before.run", "altered.run"]);
        assert!(text.stdout.contains(reason), "{}", text.stdout);
    }
}

#[test]
fn equal_target_counts_cannot_replace_a_lost_subject() {
    let project = moto();
    project.write("uv.lock", "moto: 5.2.4\n");
    let root = project.0.path();
    let worker = fs::read_to_string(root.join("worker.py")).unwrap();
    let script = worker.replace("response = {", "if r['operation'] == 'compare':\n            result['subjects'] = ['old' if result['findings'] else 'new']\n            result['targets_examined'] = 1\n            for finding in result['findings']: finding['subject'] = 'old'\n        response = {");
    project.write("worker.py", script);
    assert_eq!(
        project.run(&["--save-run", "before.run", "uv.lock"]).code,
        Some(1)
    );
    project.write("uv.lock", "moto: 5.2.7\n");
    assert_eq!(
        project.run(&["--save-run", "after.run", "uv.lock"]).code,
        Some(0)
    );
    let report = project
        .invoke(&[
            "run-diff",
            "before.run",
            "after.run",
            "--output-format",
            "json",
        ])
        .report();
    assert_eq!(report["counts"]["uncertain"], 1, "{report}");
    assert!(report.to_string().contains("subject coverage missing"));
    let mut before: Value =
        serde_json::from_slice(&fs::read(root.join("before.run")).unwrap()).unwrap();
    before["file_sets"][0]["comparison"]["subjects"] = json!(["replacement"]);
    for artifact in before["artifacts"].as_array_mut().unwrap() {
        for finding in artifact["findings"].as_array_mut().unwrap() {
            finding["subject"] = json!("replacement");
        }
    }
    project.write("replacement.run", before.to_string());
    let replaced = project
        .invoke(&[
            "run-diff",
            "before.run",
            "replacement.run",
            "--output-format",
            "json",
        ])
        .report();
    assert_eq!(replaced["counts"]["uncertain"], 1, "{replaced}");
    assert_eq!(replaced["counts"]["new"], 1, "{replaced}");
    for (count, reason) in [(0, "zero targets"), (2, "count conflicts")] {
        before["file_sets"][0]["worker_targets"] = json!(count);
        project.write("count.run", before.to_string());
        let check = project
            .invoke(&[
                "run-diff",
                "count.run",
                "after.run",
                "--output-format",
                "json",
            ])
            .report();
        assert_eq!(check["counts"]["uncertain"], 1, "{check}");
        assert!(check.to_string().contains(reason), "{check}");
        let text = project.invoke(&["run-diff", "count.run", "after.run"]);
        assert!(text.stdout.contains(reason), "{}", text.stdout);
    }
}

#[test]
fn dockerfile_repair_is_independent_of_an_unrelated_failed_input() {
    let project = moto();
    project.write("Dockerfile", "moto: 5.2.4\n");
    assert_eq!(
        project.run(&["--save-run", "old.run", "Dockerfile"]).code,
        Some(1)
    );
    project.write("Dockerfile", "moto: 5.2.7\n");
    assert_eq!(
        project
            .run(&["--save-run", "new.run", "Dockerfile", "missing.md"])
            .code,
        Some(2)
    );
    let diff = project
        .invoke(&["run-diff", "old.run", "new.run", "--output-format", "json"])
        .report();
    assert_eq!(diff["counts"]["resolved"], 1, "{diff}");
    assert!(diff.to_string().contains("missing.md"));
}

#[test]
fn augmented_menu_assignments_cannot_pass_silently() {
    let project = Project::with_worker(
        &["declarations"],
        &["pelicanconf.py"],
        r"
if r['operation'] == 'collect':
    projection = r['declarations']
    result = {'facts': [], 'errors': []}
    for menu in projection['declarations']:
        if menu['name'] not in ('MENUITEMS', 'FEATURED_ARTIFACT'):
            continue
        if not menu.get('parts'):
            result['errors'].append('unreadable ' + menu['name'])
            assert menu['value']['kind'] == 'not-evaluable'
            if menu['value'].get('reason') == 'possible mutating call':
                assert not menu.get('operator') and not menu.get('operand')
                continue
            assert menu['operator'] == '+='
        for part in menu.get('parts') or menu['operand']:
            if part.get('value', {}).get('value') == '/pages/gone.html':
                location = {'kind': 'declaration', 'identity': projection['identity'], 'fact': part['id']}
                result['facts'].append({'value': 'missing-page', 'location': location})
else:
    file = r['sets']['all']['files'][0]
    result = {'findings': [
        {'message': fact, 'requires_complete': [], 'primary':
            {'kind': 'fact', 'set': 'all', 'path': file['path'], 'index': i}}
        for i, fact in enumerate(file['facts'])
    ]}
",
    );
    let check = |menu: &str| {
        project.write(
            "pelicanconf.py",
            format!("DIRECT_TEMPLATES = ['index']\nMENUITEMS = {menu}\n"),
        );
        project.invoke_with_timeout(&["check", "--output-format", "json", "pelicanconf.py"])
    };
    let valid = "(('P', '/pages/p.html'),)";
    let broken = "(('P', '/pages/p.html'), ('Gone', '/pages/gone.html'))";
    let clean = check(valid);
    assert_eq!(clean.code, Some(0), "{}", clean.stdout);
    let original = check(broken);
    assert_eq!(original.code, Some(1), "{}", original.stdout);
    assert_eq!(original.findings(), ["pelicanconf.py: missing-page"]);
    let appended = check(&format!(
        "{valid}\nMENUITEMS += (('Gone', '/pages/gone.html'),)"
    ));
    let grouped = check(&format!(
        "{valid}\n((MENUITEMS)) += (('Gone', '/pages/gone.html'),)"
    ));
    let unknown = check(&format!("{broken}\nMENUITEMS += load_menu()"));
    let conditional = check(&format!(
        "{valid}\nif True:\n    MENUITEMS += (('Gone', '/pages/gone.html'),)"
    ));
    let featured = format!("{valid}\nFEATURED_ARTIFACT = {{'url': '/pages/p.html'}}");
    assert_eq!(check(&featured).code, Some(0));
    let changed = check(&format!("{featured}\nFEATURED_ARTIFACT['url'] += '.bad'"));
    assert_eq!(changed.code, Some(2), "{}", changed.stdout);
    assert!(
        changed
            .failures()
            .join(" ")
            .contains("unreadable FEATURED_ARTIFACT")
    );
    let mutated = check("[('P', '/pages/p.html')]\nMENUITEMS.append(('Gone', '/pages/gone.html'))");
    assert_eq!(mutated.findings(), Vec::<String>::new());
    let aliased =
        check("[('P', '/pages/p.html')]\nmenu = MENUITEMS\nmenu.append(('Gone', '/gone.html'))");
    for run in [
        &appended,
        &grouped,
        &unknown,
        &conditional,
        &mutated,
        &aliased,
    ] {
        assert_eq!(run.code, Some(2), "{}", run.stdout);
        assert!(
            run.failures().join(" ").contains("unreadable MENUITEMS"),
            "{}",
            run.stdout
        );
    }
    assert_eq!(unknown.findings(), original.findings());
    for run in [&appended, &grouped, &conditional] {
        assert_eq!(run.findings(), original.findings());
    }
}

fn parity_project(path: &str) -> Project {
    let project = Project::example();
    project.configure(&json!({"project/action-parity": {"sets":{
        "typescript":{"files":[path]}, "python":{"files":["actions.py"]}
    }}}));
    project.write(path, "const ACTIONS = [\n  'é', 'Save',\n] as const;");
    project.write("actions.py", "ACTIONS = ('é', 'Save')");
    project
}

#[test]
fn declaration_parity_runs_once_from_either_member() {
    let project = parity_project("actions.ts");
    for mismatch in [false, true] {
        if mismatch {
            project.write("actions.py", "ACTIONS = ('é', 'Open')");
        }
        for args in [
            &["."][..],
            &["actions.ts"],
            &["actions.py"],
            &["actions.ts", "actions.py"],
        ] {
            let run = project
                .invoke_with_timeout(&[&["check", "--output-format", "json"], args].concat());
            assert_eq!(
                run.code,
                Some(i32::from(mismatch)),
                "{args:?}: {} {}",
                run.stderr,
                run.stdout
            );
            let report = run.report();
            assert_eq!(report["file_sets"].as_array().unwrap().len(), 1);
            if !mismatch {
                assert_eq!(run.findings(), Vec::<String>::new());
                continue;
            }
            assert_eq!(run.findings(), ["actions.ts: ACTIONS differs from Python"]);
            let finding = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|artifact| artifact["findings"].as_array().unwrap())
                .next()
                .unwrap();
            let fragments = &finding["fragments"];
            assert_eq!(fragments[1]["path"], "actions.py");
            for (index, text, start) in [(0, "'Save'", 26), (1, "'Open'", 17)] {
                let fragment = &fragments[index];

                assert_eq!(fragment["excerpt"], text);
                assert_eq!(
                    fragment["span"],
                    json!({"start":start,"end":start+text.len()})
                );
            }
        }
    }
}

#[test]
fn declaration_gaps_do_not_pass_or_erase_known_differences() {
    let project = parity_project("actions.ts");
    let mismatch = "actions.ts: ACTIONS differs from Python";
    for (text, expected) in [
        ("const OTHER = [];", None),
        ("const ACTIONS = [;", None),
        ("const ACTIONS = ['é', ...more];", None),
        ("const ACTIONS = [...more, 'Save'];", None),
        (
            "const ACTIONS = [...more, 'x'];",
            Some("actions.ts: Unexpected action"),
        ),
        ("const ACTIONS = ['x', ...more];", Some(mismatch)),
        ("const ACTIONS = [unknown, 'x'];", Some(mismatch)),
    ] {
        project.write("actions.ts", text);
        let run = project.invoke_with_timeout(&["check", "--output-format", "json", "actions.py"]);
        assert_eq!(run.code, Some(2), "{text}: {}", run.stdout);
        assert_ne!(run.failures(), Vec::<String>::new());
        assert_eq!(
            run.findings(),
            expected.as_slice(),
            "{text}: {}",
            run.stdout
        );
    }
    let project = parity_project("actions.md");
    let run = project.invoke_with_timeout(&["check", "--output-format", "json", "actions.py"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.failures()
            .join(" ")
            .contains("omnicaliber/declarations@1"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_spread_keeps_length_differences_in_the_fixed_prefix() {
    for (ts, py, message) in [
        ("['é', 'Open', ...more, 'é']", "('é',)", "Extra action"),
        ("['é']", "('é', 'Open', *more, 'é')", "Missing action"),
    ] {
        let project = parity_project("actions.ts");
        project.write("actions.ts", format!("const ACTIONS = {ts};"));
        project.write("actions.py", format!("ACTIONS = {py}"));
        let run = project.invoke_with_timeout(&["check", "--output-format", "json", "actions.py"]);
        assert_eq!(run.code, Some(2), "{}", run.stdout);
        assert_eq!(run.findings(), [format!("actions.ts: {message}")]);
        assert!(run.failures().join(" ").contains("spread"));
    }
}

#[test]
fn recovered_declarations_keep_the_parser_error_and_located_mismatch() {
    let project = parity_project("actions.ts");
    project.write("actions.ts", "const ACTIONS = ['é','X']; const B;");
    let run = project.invoke_with_timeout(&["check", "actions.py"]);
    assert_eq!(run.code, Some(2));
    let output = format!("{}{}", run.stdout, run.stderr);
    assert!(
        output.contains("actions.ts: parse error: Missing initializer"),
        "{output}"
    );
    assert!(
        output
            .contains("actions.ts:1:23: error: project/action-parity: ACTIONS differs from Python"),
        "{output}"
    );
    assert!(output.contains("\"'X'\""), "{output}");
    assert!(output.contains("actions.py:1:18: \"'Save'\""), "{output}");
}

#[cfg(unix)]
#[test]
#[ignore = "requires git and pre-commit on PATH"]
fn staged_declarations_through_pre_commit() {
    let project = parity_project("actions.ts");
    let root = project.0.path();
    let scratch = tempfile::tempdir().unwrap();
    let run = hook_commands(scratch.path());
    configure_hook(&project, scratch.path(), &run);
    commit_fixture(root, &run);
    for (path, text) in [
        ("actions.ts", "const ACTIONS = ['é', 'Open'];"),
        ("actions.py", "ACTIONS = ('é', 'Open')"),
    ] {
        project.write(path, text);
        run(root, "git", &["add", "--", path], 0);
        let output = run(
            root,
            "pre-commit",
            &["run", "omnicaliber", "--color=never"],
            1,
        );
        assert_eq!(
            output.matches("ACTIONS differs from Python").count(),
            1,
            "{output}"
        );
        run(root, "git", &["restore", "--staged", "--worktree", path], 0);
    }
}

#[test]
fn declaration_locations_require_the_requested_projection_and_valid_evidence() {
    for requires in ["source", "declarations"] {
        let project = Project::with_worker(
            &[requires],
            &["data.ts"],
            r"
if r['operation'] == 'collect':
    if 'source' in r:
        assert 'declarations' not in r
        identity = 'unrequested'
    else:
        assert 'source' not in r
        identity = r['declarations']['identity']
    result = {'facts': [
        {'value': 1, 'location': {'kind': 'declaration', 'identity': token, 'fact': name}}
        for token, name in [('stale', 'part-0-0'), (identity, 'unknown')]
    ]}
else:
    assert not r['sets']['all']['files'][0]['facts']
    result = {'findings': []}
",
        );
        project.write("data.ts", "const A = [];");
        let run = project.invoke_with_timeout(&["check", "--output-format", "json", "data.ts"]);
        assert_eq!(run.code, Some(2));
        let errors = run.failures().join(" ");
        if requires == "source" {
            assert!(errors.contains("set must require declarations"), "{errors}");
        } else {
            assert!(errors.contains("declaration identity mismatch"), "{errors}");
            assert!(errors.contains("unknown declaration evidence"), "{errors}");
        }
    }
}

#[test]
fn saved_blog_links_compare_each_subjects_external_inputs() {
    let project = Project::with_worker(
        &["source"],
        &["pelicanconf.py"],
        r"
if r['operation'] == 'collect':
    facts = []
    for line in r['source'].splitlines():
        url = line.split(chr(39))[1]
        start = r['source'].index(url)
        facts.append({'value':url, 'location':{'kind':'source',
            'span':{'start':start, 'end':start+len(url)}}})
    result = {'facts': facts}
else:
    file = r['sets']['all']['files'][0]
    names = ['menu', 'artifact']
    offline = pathlib.Path('maintenance').exists()
    artifact = pathlib.Path(file['facts'][1])
    inputs = {'exists': str(artifact.exists()),
              'size': str(artifact.stat().st_size) if artifact.exists() else 'missing'}
    result = {'subjects': names, 'targets_examined': 2,
        'subject_dependencies': {'menu': {'values': {}}, 'artifact': {'values': inputs}},
        'findings': [{'message': 'broken ' + names[i], 'subject': names[i],
            'primary': {'kind':'fact', 'set':'all', 'path':file['path'], 'index':i}}
            for i, url in enumerate(file['facts'])
            if offline or (url != '/about/' if i == 0 else url != 'report.pdf' or not artifact.exists())]}
result['dependencies'] = {'values': {} if r['operation'] == 'collect' else {'offline': str(offline)}}
",
    );
    project.write("report.pdf", "report");
    let save = |name: &str, menu: &str, artifact: &str, code| {
        project.write(
            "pelicanconf.py",
            format!("MENUITEMS = ['{menu}']\nFEATURED = '{artifact}'\n"),
        );
        let run = project.run(&["--save-run", name, "pelicanconf.py"]);
        assert_eq!(run.code, Some(code), "{}", run.stderr);
    };
    save("before.run", "/old-about/", "old-report.pdf", 1);
    save("menu.run", "/about/", "old-report.pdf", 1);
    save("both.run", "/about/", "report.pdf", 0);
    project.write("other.pdf", "report");
    save("stable.run", "/old-about/", "other.pdf", 1);
    project.write("maintenance", "");
    save("offline.run", "/about/", "report.pdf", 1);
    fs::remove_file(project.0.path().join("worker.py")).unwrap();
    let diff = |old: &str, new: &str| {
        project
            .invoke(&["run-diff", old, new, "--output-format", "json"])
            .report()
    };
    check_unattributed_finding(&project);
    let menu = diff("before.run", "menu.run");
    assert_eq!(menu["counts"]["resolved"], 1, "{menu}");
    assert_eq!(menu["counts"]["unchanged"], 1, "{menu}");
    let both = diff("before.run", "both.run");
    assert_eq!(both["counts"]["resolved"], 1, "{both}");
    assert_eq!(both["counts"]["uncertain"], 1, "{both}");
    let reason = "subject artifact dependencies changed";
    assert!(both.to_string().contains(reason));
    assert!(
        project
            .invoke(&["run-diff", "before.run", "both.run"])
            .stdout
            .contains(reason)
    );

    assert_eq!(diff("stable.run", "both.run")["counts"]["resolved"], 2);
    let stable: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("both.run")).unwrap()).unwrap();
    let pointer = "/file_sets/0/comparison/subject_dependencies";
    for (value, reason) in [
        (Value::Null, "declaration missing"),
        (json!({"values":{"exists":null}}), "dependency unknown"),
    ] {
        let mut missing = stable.clone();
        missing.pointer_mut(pointer).unwrap()["artifact"] = value;
        project.write("missing.run", missing.to_string());
        let report = diff("stable.run", "missing.run");
        assert_eq!(report["counts"]["resolved"], 1, "{report}");
        assert!(report.to_string().contains(reason), "{report}");
    }
    let mut incomplete = stable.clone();
    incomplete["file_sets"][0]["comparison"]
        .as_object_mut()
        .unwrap()
        .remove("subject_dependencies");
    project.write("incomplete.run", incomplete.to_string());
    let incomplete = diff("stable.run", "incomplete.run");
    assert_eq!(incomplete["counts"]["uncertain"], 2);
    assert!(
        incomplete
            .to_string()
            .contains("missing subject dependency scope")
    );
    let shared = diff("offline.run", "both.run");
    assert_eq!(shared["counts"]["uncertain"], 2, "{shared}");
    assert!(shared.to_string().contains("compare dependency changed"));
}

fn check_unattributed_finding(project: &Project) {
    let before: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("before.run")).unwrap()).unwrap();
    for key in [Value::Null, json!("unknown")] {
        let mut altered = before.clone();
        let findings = altered["artifacts"][0]["findings"].as_array_mut().unwrap();
        let menu = findings
            .iter_mut()
            .find(|f| f["subject"] == "menu")
            .unwrap();
        menu["subject"] = key;
        project.write("unattributed.run", altered.to_string());
        let report = project
            .invoke(&[
                "run-diff",
                "before.run",
                "unattributed.run",
                "--output-format",
                "json",
            ])
            .report();
        assert_eq!(report["counts"]["resolved"], 0, "{report}");
        assert_eq!(report["counts"]["new"], 1, "{report}");
        assert_eq!(report["counts"]["uncertain"], 1, "{report}");
        assert!(
            report
                .to_string()
                .contains("finding conflicts with subject coverage")
        );
    }
}

#[test]
fn listed_selectors_run_one_plugin_case_even_when_names_repeat() {
    let project = Project::example();
    project.configure(&json!({
        ACTIONS: {"sets":{"workflows":{"files":["ci/*.yml"]}}},
        "project/flag-has-entry": {"sets":{
            "usages":{"files":["src/*.ts"]}, "registry":{"files":["flags.json"]}
        }}
    }));
    let name = "missing from the skill";
    let first = "@1.1::my%20cases.json::project/one-action-version::missing%20from%20the%20skill";
    let action = |name: &str| {
        json!({"rule":ACTIONS,"name":name,
        "files":[{"path":"ci/a.yml","text":workflow("checkout@v5")}]})
    };
    project.write(
        "my cases.json",
        json!({"config":"omnicaliber.json","cases":[
            action(name),
            {"rule":"project/flag-has-entry","name":name,"files":[
                {"path":"flags.json","text":"{}"},{"path":"src/a.ts","text":""}]},
            {"rule":ACTIONS,"name":name,"files":[{"path":"ci/a.yml","fixture":"absent.yml"}]},
            action(first),
            action("a::b [1]'$%20\n")
        ]})
        .to_string(),
    );
    let run = |args: &[&str]| {
        project
            .invoke_with_timeout(&[&["plugin", "test-suite", "my cases.json"][..], args].concat())
    };
    let manifest = fs::read(project.0.path().join("project.json")).unwrap();
    let mut probe: Value = serde_json::from_slice(&manifest).unwrap();
    probe["command"] = json!(["python3", "-c", "open('started', 'w').close()"]);
    project.write("project.json", probe.to_string());
    let list = run(&["--list"]);
    assert_eq!(list.code, Some(0), "{}", list.stderr);
    let ids: Vec<_> = list.stdout.lines().collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(ids[0], first);
    assert!(ids[4].ends_with("a%3A%3Ab%20%5B1%5D%27%24%2520%0A"));
    let ambiguous = run(&["--case", name]);
    assert_eq!(ambiguous.code, Some(2));
    assert!(ambiguous.stderr.contains("--case"));
    assert!(ambiguous.stderr.contains(&ids[..3].join("\n")));
    let unknown = run(&["--case", "@1.1::wrong"]);
    assert_eq!(unknown.code, Some(2));
    assert!(unknown.stderr.contains("--list"));
    assert!(!project.0.path().join("started").exists());
    project.write("project.json", manifest);
    for (index, id) in ids.iter().enumerate() {
        let one = run(&["--case", id]);
        assert_eq!(
            one.code,
            Some(i32::from(index == 2)),
            "{id} {} {}",
            one.stdout,
            one.stderr
        );
        assert_eq!(
            one.stdout
                .lines()
                .filter(|line| line.starts_with("ok ") || line.starts_with("FAIL "))
                .count(),
            1
        );
        match index {
            0 => assert!(one.stdout.contains(&format!("ok {ACTIONS} :: {name}"))),
            1 => assert!(one.stdout.contains("ok project/flag-has-entry")),
            2 => assert!(one.stdout.contains("absent.yml")),
            3 => assert!(one.stdout.contains(first)),
            _ => assert!(one.stdout.contains("a::b [1]")),
        }
    }
}

#[test]
fn long_duplicate_names_fit_in_one_selector_argument() {
    let project = Project::example();
    let name = "!".repeat(50_000);
    let case = json!({"rule":ACTIONS,"name":name,
        "files":[{"path":"ci/a.yml","text":workflow("checkout@v5")}]});
    project.write(
        "cases.json",
        json!({"config":"omnicaliber.json","cases":[case,case]}).to_string(),
    );
    let list = project.invoke_with_timeout(&["plugin", "test-suite", "cases.json", "--list"]);
    assert_eq!(list.code, Some(0), "{}", list.stderr);
    let ids: Vec<_> = list.stdout.lines().collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        assert!(id.len() < 1024);
        let one =
            project.invoke_with_timeout(&["plugin", "test-suite", "cases.json", "--case", id]);
        assert_eq!(one.code, Some(0), "{}", one.stderr);
        assert_eq!(one.stdout.trim(), format!("ok {ACTIONS} :: {name}"));
    }
}

#[test]
fn focus_across_suites_preserves_expected_stops_and_isolated_inputs() {
    let project = Project::example();
    let suite = |name: &str| {
        json!({"config":"../omnicaliber.json","cases":[
            {"rule":ACTIONS,"name":"clean","files":[{"path":"ci/a.yml","fixture":"good.txt"}]},
            {"rule":ACTIONS,"name":name,"files":[{"path":"ci/a.yml","fixture":"good.txt"},{"path":"ci/b.yml","text":workflow("broken")}],
             "stop":{"rule":ACTIONS,"status":"incomplete","set":"workflows","member":"ci/b.yml","reason_contains":"has no version"}}
        ]})
    };
    project.write("tests/a.json", suite("stop [1]").to_string());
    let mut second = suite("second");
    second["cases"][0]["files"][0]["fixture"] = json!("second.txt");
    project.write("tests/b.json", second.to_string());
    let run = |args: &[&str]| {
        project.invoke_with_timeout(
            &[
                &["plugin", "test-suite", "tests/a.json", "tests/b.json"][..],
                args,
            ]
            .concat(),
        )
    };
    let list = run(&["--list"]);
    assert_eq!(list.code, Some(0), "{}", list.stderr);
    assert!(
        list.stdout
            .contains("@2.2::tests/b.json::project/one-action-version::second")
    );
    for (name, reason) in [("clean", "ambiguous"), ("Stop [1]", "no case matches")] {
        let bad = run(&["--case", name]);
        assert_eq!(bad.code, Some(2));
        assert!(bad.stderr.contains(reason), "{}", bad.stderr);
    }
    for bytes in [None, Some(&[0xff][..])] {
        if let Some(content) = bytes {
            project.write("tests/good.txt", content);
        }
        let missing = run(&["--case", "stop [1]"]);
        assert_eq!(missing.code, Some(1));
        assert!(
            missing.stdout.contains("tests/good.txt"),
            "{}",
            missing.stdout
        );
    }
    project.write("tests/good.txt", workflow("checkout@v5"));
    let clean: Vec<_> = list
        .stdout
        .lines()
        .filter(|id| id.ends_with("::clean"))
        .collect();
    assert_eq!(clean.len(), 2);
    let first = run(&["--case", clean[0]]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(first.stdout.trim(), format!("ok {ACTIONS} :: clean"));
    let missing = run(&["--case", clean[1]]);
    assert_eq!(missing.code, Some(1));
    assert!(missing.stdout.contains("second.txt"));
    project.write("tests/second.txt", workflow("checkout@v5"));
    let full = run(&[]);
    assert_eq!(full.code, Some(0), "{} {}", full.stderr, full.stdout);
    let focused = run(&["--case", "stop [1]"]);
    assert_eq!(focused.code, Some(0));
    assert!(focused.stdout.contains("expected stop"));
    assert!(!focused.stdout.contains("clean"));
    assert!(full.stdout.contains(&focused.stdout));
    let mut invalid = suite("second");
    for entry in [
        json!({"path":"ci/a.yml","fixture":"../bad"}),
        json!({"path":"ci/a.yml","fixture":"good.txt","text":""}),
        json!({"path":"ci/a.yml"}),
    ] {
        invalid["cases"][0]["files"][0] = entry;
        project.write("tests/b.json", invalid.to_string());
        assert_eq!(run(&["--case", "stop [1]"]).code, Some(2));
    }
    project.configure(&json!({ACTIONS:{"sets":{"workflows":{"files":["ci/*.yml","ci/c.yml"]}}}}));
    let gap =
        project.invoke_with_timeout(&["plugin", "test-suite", "tests/a.json", "--case", "clean"]);
    assert_eq!(gap.code, Some(1), "{} {}", gap.stdout, gap.stderr);
    assert!(gap.stdout.contains("ci/c.yml"), "{}", gap.stdout);
}

#[test]
fn preview_and_findings_distinguish_static_keys_values_and_computed_keys() {
    let project = Project::with_worker(
        &["declarations"],
        &["flags.ts"],
        r"
if r['operation'] == 'collect':
    view = r['declarations']
    part = view['declarations'][0]['parts'][1]
    result = {'facts':[{'value':part['key'], 'location':{'kind':'declaration','identity':view['identity'],'fact':part['key_id']}}]}
else:
    result = {'findings':[{'message':'missing from docs','requires_complete':[],
        'primary':{'kind':'fact','set':'all','path':'flags.ts','index':0}}]}
",
    );
    for (path, source) in [
        (
            "flags.ts",
            r#"const FLAGS = {"ads-hide": true, [key]: load(), ...other, nested: [...items]}"#,
        ),
        (
            "flags.py",
            r#"FLAGS = {"ads-hide": True, key: load(), **other, "nested": [*items]}"#,
        ),
    ] {
        project.write(path, source);
        let preview = project.invoke_with_timeout(&["plugin", "preview-declarations", path]);
        assert_eq!(
            preview.code,
            Some(0),
            "{} {}",
            preview.stderr,
            preview.stdout
        );
        let view = preview.report();
        let parts = &view["facts"]["declarations"][0]["parts"];
        let quote = |id: &Value| {
            let span = &view["locations"][id.as_str().unwrap()];
            let offset = |key: &str| usize::try_from(span[key].as_u64().unwrap()).unwrap();
            &source[offset("start")..offset("end")]
        };
        assert_eq!(quote(&parts[1]["key_id"]), r#""ads-hide""#);
        assert_eq!(quote(&parts[1]["id"]).to_lowercase(), "true");
        assert_eq!(quote(&parts[2]["computed_key_id"]), "key");
        assert_eq!(parts[2]["value"]["kind"], "not-evaluable");
        assert_eq!(parts[3]["kind"], "spread");
        assert_eq!(parts[5]["kind"], "spread");
    }
    let check = project.invoke_with_timeout(&["check", "--output-format", "json", "flags.ts"]);
    assert_eq!(check.code, Some(1), "{} {}", check.stderr, check.stdout);
    assert_eq!(
        check.report()["artifacts"][0]["findings"][0]["fragments"][0]["excerpt"],
        r#""ads-hide""#
    );
    project.write("flags.ts", "const GOOD = [1]; const BAD = ;");
    let partial = project.invoke_with_timeout(&["plugin", "preview-declarations", "flags.ts"]);
    assert_eq!(partial.code, Some(2));
    assert_eq!(partial.report()["facts"]["complete"], false);
}

#[test]
fn missing_executable_names_each_affected_set_once() {
    let project = Project::example();
    project.flags();
    project.configure(&json!({
        ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}},
        "project/flag-has-entry": {"sets": {
            "usages": {"files": ["src/*.ts"]},
            "registry": {"files": ["flags.json"]}
        }}
    }));
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    manifest["command"][0] = json!("absent-1175");
    project.write("project.json", manifest.to_string());
    let check = project.invoke_with_timeout(&["check", "flags.json", "ci/a.yml"]);
    assert_eq!(check.code, Some(2));
    for text in [
        "absent-1175",
        "set registry: flags.json",
        "set usages: src/a.ts (1 other file failed)",
        "set workflows: ci/a.yml (2 other files failed)",
    ] {
        assert_eq!(check.stderr.matches(text).count(), 1, "{}", check.stderr);
    }
}

#[test]
fn worker_reasons_resembling_launch_errors_keep_withheld_findings() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        r"
if r['operation'] == 'collect':
    result = {'facts': [], 'errors': ['cannot start comparison'] if r['path'] == 'b.md' else []}
else:
    result = {'findings': [{'message': 'uncertain', 'requires_complete': ['all'],
        'primary': {'kind': 'file', 'path': 'a.md'}}]}
",
    );
    project.write("a.md", "One");
    project.write("b.md", "Two");
    let check = project.invoke_with_timeout(&["check", "a.md"]);
    assert_eq!(check.code, Some(2));
    assert!(
        check.stderr.contains("b.md: cannot start comparison"),
        "{}",
        check.stderr
    );
    assert!(
        check.stderr.contains("1 finding withheld"),
        "{}",
        check.stderr
    );
}

#[test]
fn worker_launch_errors_span_sets_and_documents_without_skipping_later_inputs() {
    let project = Project::with_worker(
        &["source"],
        &["a.md", "b.md"],
        r"
if r['path'] in ['a.md', 'b.md']:
    sys.exit('lock mismatch 17')
if r['path'] == 'c.md':
    sys.exit('lock mismatch 18')
result = {'findings': [{'message': 'started later', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 3}}}]}
",
    );
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    manifest["rules"]["document"] =
        json!({"requires": ["prose"], "options_schema": {"type": "object"}});
    project.write("project.json", manifest.to_string());
    project.configure(&json!({
        "project/check": {"sets": {"all": {"files": ["a.md", "b.md"]}}},
        "project/document": {},
        "omnicaliber/no-em-dash": {}
    }));
    for path in ["a.md", "b.md", "c.md", "d.md"] {
        project.write(path, "One \u{2014} two.\n");
    }
    let check = |options: &[&str]| {
        project.invoke_with_timeout(
            &[
                &["check", "--jobs", "1"][..],
                options,
                &["a.md", "b.md", "c.md", "d.md"],
            ]
            .concat(),
        )
    };
    let text = check(&[]);
    assert_eq!(text.code, Some(2), "{}", text.stderr);
    for expected in [
        "lock mismatch 17",
        "lock mismatch 18",
        "3 failures affecting 2 files",
        "project/check set all: a.md",
        "project/document: a.md",
        "c.md: project/document",
        "--verbose",
    ] {
        assert_eq!(text.stderr.matches(expected).count(), 1, "{}", text.stderr);
    }
    assert_eq!(text.stdout.matches("omnicaliber/no-em-dash").count(), 4);
    assert!(text.stdout.contains("started later"), "{}", text.stdout);
    let verbose = check(&["--verbose"]);
    assert_eq!(verbose.stderr.matches("lock mismatch 17").count(), 1);
    assert!(verbose.stderr.contains("b.md"), "{}", verbose.stderr);
    let json = check(&["--output-format", "json"]);
    assert_eq!(json.code, Some(2));
    let report = json.report();
    let artifacts = report["artifacts"].as_array().unwrap();
    for artifact in &artifacts[..2] {
        assert!(
            artifact["failures"][0]["message"]
                .as_str()
                .unwrap()
                .contains("lock mismatch 17")
        );
    }
    let members = report["file_sets"][0]["sets"]["all"]["members"]
        .as_array()
        .unwrap();
    assert_eq!(members.len(), 2);
    for member in members {
        assert!(
            member["error"]
                .as_str()
                .unwrap()
                .contains("lock mismatch 17")
        );
    }
}

#[test]
fn missing_programs_group_by_worker_and_leave_returned_errors_alone() {
    let project = Project(tempfile::tempdir().unwrap());
    let mut plugins = Vec::new();
    for id in ["alpha", "beta", "gamma"] {
        let manifest = format!("{id}.json");
        let command = if id == "gamma" {
            project.write(
                "worker.py",
                common::worker(
                    id,
                    r#"
result = {'findings': [], 'errors': ['executable "missing-1228" not found on PATH']}
"#,
                ),
            );
            json!(["python3", "./worker.py"])
        } else {
            json!(["missing-1228"])
        };
        project.write(
            &manifest,
            json!({
                "protocol": 2, "id": id, "version": "1.0.0", "command": command,
                "rules": {"check": {"requires": ["source"], "options_schema": {"type": "object"}}}
            })
            .to_string(),
        );
        plugins.push(json!({"manifest": manifest, "version": "1.0.0"}));
    }
    project.write(
        "omnicaliber.json",
        common::only(json!({
            "plugins": plugins,
            "rules": {"alpha/check": {}, "beta/check": {}, "gamma/check": {}}
        }))
        .to_string(),
    );
    project.write("a.md", "One");
    project.write("b.md", "Two");
    let check = project.invoke_with_timeout(&["check", "a.md", "b.md"]);
    assert_eq!(check.code, Some(2));
    assert_eq!(
        check.stderr.matches("2 failures affecting 2 files").count(),
        2,
        "{}",
        check.stderr
    );
    for expected in [
        "alpha/check",
        "beta/check",
        "a.md: gamma/check",
        "b.md: gamma/check",
    ] {
        assert_eq!(
            check.stderr.matches(expected).count(),
            1,
            "{}",
            check.stderr
        );
    }
}

#[tokio::test]
async fn watch_lists_all_failed_worker_paths_only_when_verbose() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let project = Project::with_worker(&["source"], &["*.md"], "sys.exit('broken launcher')");
    project.write("a.md", "One");
    project.write("b.md", "Two");
    for verbose in [false, true] {
        let mut command = tokio::process::Command::from(project.command(&["--watch", "a.md"]));
        if verbose {
            command.arg("--verbose");
        }
        let mut child = command
            .kill_on_drop(true)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut stderr = String::new();
        tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(line) = lines.next_line().await.unwrap() {
                if line == "omnicaliber: errors (see above)" {
                    return;
                }
                stderr.push_str(&line);
                stderr.push('\n');
            }
            panic!("watch stopped: {stderr}");
        })
        .await
        .expect("watch cycle timed out");
        assert_eq!(stderr.matches("broken launcher").count(), 1, "{stderr}");
        assert!(stderr.contains("a.md"), "{stderr}");
        assert_eq!(stderr.contains("b.md"), verbose, "{stderr}");
        assert_eq!(stderr.contains("Use --verbose"), !verbose, "{stderr}");
    }
}

fn operation_project() -> (Project, Value, String) {
    let project = Project(tempfile::tempdir().unwrap());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let contract = "site/operation@1";
    let schemas = json!({contract:{
        "type":"object","required":["method","path","role"],
        "properties":{"method":{"enum":["GET","PUT"]},"path":{"type":"string"},
                      "role":{"enum":["definition","reference"]}}
    }});
    let consumer = json!({"sets":{"definition":{"view":contract},"reference":{"view":contract}},
        "options_schema":{"type":"object"}});
    let provider = json!({"provides":contract,"sets":{
        "definition":{"requires":["source"]},"reference":{"requires":["source"]}},
        "options_schema":{"type":"object","required":["prefix"]}});
    project.write(
        "routes.json",
        json!({
            "id":"routes","protocol":2,"version":"1.0.0","command":["node","./routes.mts"],
            "view_schemas":schemas, "rules":{"read":provider,"check":consumer}
        })
        .to_string(),
    );
    project.write(
        "docs.json",
        json!({
            "id":"docs","protocol":2,"version":"1.0.0","command":["python3","./docs.py"],
            "view_schemas":schemas, "rules":{"check":consumer}
        })
        .to_string(),
    );
    let script = r"import { appendFileSync } from 'node:fs';
import { Worker, fileSetRule, Incomplete } from 'SDK';
const options = value => value;
await new Worker('routes','1.0.0',{
 read: fileSetRule({options, *collect(member, options) {
   appendFileSync(member.root+'/calls', member.set+' '+member.path+'\n');
   for (const row of member.source.matchAll(/[^\n]+/g)) {
     if (row[0] === 'fail') throw new Error('provider failed');
     const [method, path] = row[0].split(' ');
     if (!path?.startsWith('/')) { yield new Incomplete('dynamic route'); continue; }
     yield member.sourceFact(row.index,row.index+row[0].length,
        {method,path:options.prefix+path,role:member.set});
   }
 }}),
 check: fileSetRule({options, *compare(sets) {
   for (const fact of sets.definition.facts) {
     if (fact.value.role === 'definition') yield fact.finding('known '+fact.value.path,{requiresComplete:[]});
   }
 }})
}).serve();
".replace("SDK",root.join("javascript/src/worker.ts").to_str().unwrap());
    project.write("routes.mts", &script);
    project.write(
        "docs.py",
        format!(
            r#"import sys
sys.path.insert(0, {})
from omnicaliber_worker import Worker, FileSetRule
def compare(sets, options):
    for fact in sets["reference"].facts:
        if not any(all(item.value[k] == fact.value[k] for k in ("method","path"))
                   for item in sets["definition"].facts):
            yield fact.finding("undefined " + fact.value["path"], requires_complete=["definition"])
Worker("docs","1.0.0",{{"check":FileSetRule(compare=compare)}}).serve()
"#,
            json!(root.join("python"))
        ),
    );
    let binding = |pattern: &str| json!({"provider":"routes/read","options":{"prefix":"/api"},"roles":{"definition":{"files":[pattern]}}});
    let sets = json!({"definition":{"view":"server"},"reference":{"view":"server"}});
    let mut config = common::only(json!({
        "plugins":[{"manifest":"routes.json","version":"1.0.0"},{"manifest":"docs.json","version":"1.0.0"}],
        "semantic_views":{"server":binding("app.txt")},
        "rules":{"routes/check":{"sets":sets},"docs/check":{"sets":sets}}
    }));
    config["semantic_views"]["server"]["roles"]["reference"] = json!({"files":["guide*.txt"]});
    project.write("app.txt", "GET /a\n");
    project.write("guide.txt", "PUT /a\n");
    (project, config, script)
}

#[test]
fn semantic_view_example_uses_the_same_options_for_three_roles() {
    let project = Project(tempfile::tempdir().unwrap());
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/file-sets");
    let mut config: Value =
        serde_json::from_str(include_str!("../../examples/file-sets/roles.json")).unwrap();
    config["plugins"][0]["manifest"] = json!(examples.join("inventory.json"));
    project.write("omnicaliber.json", common::only(config).to_string());
    project.write("client.ts", "// endpoint GET /users\n");
    project.write("server.py", "# endpoint PUT /users\n");
    project.write("api.md", "endpoint GET /users\n");
    let check = || project.invoke_with_timeout(&["check", "--output-format", "json", "api.md"]);
    assert_eq!(check().findings(), ["server.py: Document PUT /users"]);
    let preview = || project.invoke_with_timeout(&["plugin", "preview-view", "api", "markdown"]);
    project.write("api.md", "endpoint GET /users\nendpoint dynamic\n");
    let partial = preview();
    assert_eq!(partial.code, Some(2));
    let member = &partial.report()["members"][0];
    assert_eq!(member["errors"], json!(["Malformed route at line 2"]));
    assert_eq!(member["occurrences"][0]["value"]["method"], "GET");
    project.write("api.md", "endpoint GET /users\nendpoint PUT /users\n");
    assert_eq!(check().code, Some(0));
    project.write("client.ts", "// endpoint get /Projects\n");
    project.write("server.py", "# endpoint put /users\n");
    project.write("api.md", "endpoint GET /Projects\nendpoint PUT /users\n");
    assert_eq!(check().code, Some(0));
    project.write("client.ts", "// endpoint get /projects\n");
    assert_eq!(check().findings(), ["client.ts: Document GET /projects"]);
    project.write("client.ts", "// endpoint put /Projects\n");
    project.write("server.py", "# endpoint get /users\n");
    assert_eq!(
        check().findings(),
        [
            "client.ts: Document PUT /Projects",
            "server.py: Document GET /users"
        ]
    );
    fs::remove_file(project.0.path().join("api.md")).unwrap();
    let missing = preview();
    assert_eq!(missing.code, Some(2));
    assert_eq!(missing.report()["complete"], false);
}

#[test]
fn semantic_view_preview_without_consumers_retains_partial_facts() {
    let (project, mut config, _) = operation_project();
    config["rules"] = json!({});
    project.write("omnicaliber.json", config.to_string());
    let preview =
        || project.invoke_with_timeout(&["plugin", "preview-view", "server", "definition"]);
    project.write("app.txt", "");
    let empty = preview();
    assert_eq!(empty.code, Some(0), "{}", empty.stderr);
    assert_eq!(empty.report()["members"][0]["occurrences"], json!([]));
    project.write("app.txt", "GET /a\nBAD /b\ndynamic");
    let partial = preview();
    assert_eq!(partial.code, Some(2));
    let report = partial.report();
    assert_eq!(report["complete"], false);
    assert_eq!(report["provider"], "routes/read");
    assert_eq!(report["role"], "definition");
    assert_eq!(report["capability"], "site/operation@1");
    assert_eq!(
        report["members"][0]["occurrences"],
        json!([{
            "value":{"method":"GET","path":"/api/a","role":"definition"},
            "spans":[{"start":0,"end":6,"line":1,"column":1,"source":"GET /a"}]
        }])
    );
    assert!(partial.stdout.contains("dynamic route"));
    assert!(partial.stdout.contains("invalid occurrence"));
    assert_eq!(
        fs::read_to_string(project.0.path().join("calls")).unwrap(),
        "definition app.txt\ndefinition app.txt\n"
    );
    project.write("app.txt", "é\r\nGET /é\n");
    let compact = project.invoke_with_timeout(&[
        "plugin",
        "preview-view",
        "server",
        "definition",
        "--summary",
    ]);
    assert_eq!(compact.code, Some(2), "{}", compact.stderr);
    let row = &compact.report()["members"][0];
    assert_eq!(row["complete"], false);
    assert_eq!(
        row["occurrences"][0]["spans"],
        json!([{"line":2,"column":1,"source":"GET /é"}])
    );
    assert!(row.get("snapshot").is_none());
    project.write("app.txt", "GET /a\n".repeat(512));
    let large = project.invoke_with_timeout(&[
        "plugin",
        "preview-view",
        "server",
        "definition",
        "--summary",
    ]);
    assert_eq!(large.code, Some(0), "{}", large.stderr);
    let facts = &large.report()["members"][0]["occurrences"];
    assert_eq!(facts.as_array().unwrap().len(), 512);
    assert_eq!(facts[511]["spans"][0]["line"], 512);
}

#[test]
fn semantic_view_contracts_and_roles_fail_before_collection() {
    let (project, config, _) = operation_project();
    let reject = |settings: &Value, message: &str| {
        project.write("omnicaliber.json", settings.to_string());
        let run = project.invoke_with_timeout(&["check", "app.txt"]);
        assert_eq!(run.code, Some(2));
        assert!(run.stderr.contains(message), "{}", run.stderr);
        assert!(!project.0.path().join("calls").exists());
    };
    let mut invalid = config.clone();
    invalid["semantic_views"]["server"]["roles"]
        .as_object_mut()
        .unwrap()
        .remove("reference");
    reject(&invalid, "has no role reference");
    invalid["semantic_views"]["server"]["roles"]["other"] = json!({"files":["app.txt"]});
    reject(&invalid, "declared provider role");
    let docs = fs::read_to_string(project.0.path().join("docs.json")).unwrap();
    project.write(
        "docs.json",
        docs.replace(
            r#""view_schemas":{"#,
            r#""view_schemas":{"site/operation@1":{},"#,
        ),
    );
    reject(&config, "duplicate key");
    project.write(
        "docs.json",
        docs.replace("site/operation@1", "site/operation@2"),
    );
    reject(&config, "incompatible provider");
    let mut manifest: Value = serde_json::from_str(&docs).unwrap();
    manifest["view_schemas"] = json!({});
    project.write("docs.json", manifest.to_string());
    reject(&config, "missing view_schemas");
}

fn cache_project() -> (Project, Value, String) {
    let (project, config, script) = operation_project();
    let root = project.0.path();
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let script = script
        .replace(
            "*collect(member, options) {",
            "*collect(member, options, declareDependencies) { declareDependencies({});",
        )
        .replace(
            "*compare(sets) {",
            "*compare(sets) { appendFileSync('comparisons', 'routes\\n');",
        );
    project.write("routes.mts", &script);
    project.write(
        "docs.py",
        read("docs.py").replace(
            "    for fact",
            "    with open('comparisons', 'a') as log: print('docs', file=log)\n    for fact",
        ),
    );
    let mut manifest: Value = serde_json::from_str(&read("routes.json")).unwrap();
    manifest["rules"]["read"]["implementation_files"] = json!(["helper.txt"]);
    project.write("routes.json", manifest.to_string());
    project.write("helper.txt", "one");
    (project, config, script)
}

fn check_collections(
    project: &Project,
    config: &Value,
    flags: &[&str],
    calls: usize,
    code: i32,
) -> Run {
    let read = |name: &str| fs::read_to_string(project.0.path().join(name)).unwrap();
    project.write("omnicaliber.json", config.to_string());
    project.write("calls", "");
    project.write("comparisons", "");
    let mut args = vec![
        "check",
        "--cache-dir",
        "local",
        "--output-format",
        "json",
        "app.txt",
    ];
    args.extend_from_slice(flags);
    let output = project.invoke_with_timeout(&args);
    assert_eq!(
        output.code,
        Some(code),
        "{} {}",
        output.stderr,
        output.stdout
    );
    assert_eq!(read("calls").lines().count(), calls, "{}", output.stderr);
    let comparisons = read("comparisons");
    assert!(comparisons.contains("docs") && comparisons.contains("routes"));
    output
}

#[test]
fn markdown_definition_edit_invalidates_collected_destinations() {
    let (project, mut config, script) = cache_project();
    let manifest = project.0.path().join("routes.json");
    let mut routes: Value = serde_json::from_str(&fs::read_to_string(manifest).unwrap()).unwrap();
    routes["rules"]["read"]["sets"]["reference"]["requires"] = json!(["source", "markdown_tree@1"]);
    project.write("routes.json", routes.to_string());
    project.write(
        "routes.mts",
        script.replace(
            "   for (const row",
            r"   if (member.set === 'reference') {
     for (const node of member.markdownTree) {
       if (node.kind === 'link') yield member.sourceFact(node.start, node.end,
         {method:'GET', path:options.prefix+node.destination, role:member.set});
     }
     return;
   }
   for (const row",
        ),
    );
    config["semantic_views"]["server"]["roles"]["reference"] = json!({"files":["guide.md"]});
    project.write("guide.md", "[route]\n\n[route]: /a\n");
    check_collections(&project, &config, &[], 2, 1);
    check_collections(&project, &config, &[], 0, 1);
    project.write("guide.md", "[route]\n\n[route]: /b\n");
    let changed = check_collections(&project, &config, &[], 1, 1);
    assert!(
        changed.stdout.contains("undefined /api/b"),
        "{}",
        changed.stdout
    );
}

#[test]
fn semantic_view_reuses_only_complete_independent_members() {
    let (project, config, _) = cache_project();
    let root = project.0.path();
    project.write("salt", [42; 32]);
    let fresh = check_collections(&project, &config, &["--no-cache"], 2, 1).report();
    check_collections(&project, &config, &["--format", "text"], 2, 1);
    let hits = check_collections(
        &project,
        &config,
        &[
            "--format",
            "text",
            "--cache-diagnostics",
            "trace",
            "--trace-salt",
            "salt",
        ],
        0,
        1,
    )
    .report();
    for field in ["artifacts", "file_sets"] {
        assert_eq!(fresh[field], hits[field]);
    }
    let trace: Value =
        serde_json::from_str(&fs::read_to_string(root.join("trace")).unwrap()).unwrap();
    assert_eq!(
        trace["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["step"] == "semantic_view" && e["outcome"] == "hit")
            .count(),
        2
    );
    check_collections(&project, &config, &["--no-cache"], 2, 1);
    check_collections(&project, &config, &["--cache-namespace", "other"], 2, 1);
    for entry in fs::read_dir(root.join("local/views")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none() {
            fs::write(path, "broken").unwrap();
        }
    }
    check_collections(&project, &config, &[], 2, 1);
    project.write("guide2.txt", "GET /b");
    check_collections(&project, &config, &[], 1, 1);
    fs::remove_file(root.join("guide.txt")).unwrap();
    assert_eq!(
        check_collections(&project, &config, &[], 0, 1)
            .findings()
            .len(),
        2
    );
    project.write("app.txt", "GET /a\nGET dynamic\nBAD /b");
    for _ in 0..2 {
        let partial = check_collections(&project, &config, &[], 1, 2);
        assert_eq!(partial.findings(), ["app.txt: known /api/a"]);
        assert!(partial.stdout.contains("dynamic route"));
        assert!(partial.stdout.contains("invalid occurrence"));
    }
    project.write("app.txt", "GET /b");
    assert_eq!(
        check_collections(&project, &config, &[], 1, 1).findings(),
        ["app.txt: known /api/b"]
    );
}

#[test]
fn semantic_view_does_not_publish_under_an_old_helper_revision() {
    let (project, mut config, script) = cache_project();
    config["semantic_views"]["server"]["roles"]["reference"] =
        json!({"optional_files":["absent.txt"]});
    let script = script
        .replace(
            "import { appendFileSync }",
            "import { appendFileSync, existsSync, readFileSync }",
        )
        .replace(
            "declareDependencies({});",
            r"declareDependencies({});
        if (member.set === 'definition') {
            if (existsSync('change')) appendFileSync('helper.txt', 'changed');
            options.prefix = '/' + readFileSync('helper.txt', 'utf8');
        }",
        );
    project.write("routes.mts", script);
    project.write("change", "");
    project.write("app.txt", "GET /b");
    let changed = check_collections(&project, &config, &[], 1, 2);
    assert!(changed.stdout.contains("changed during evaluation"));
    fs::remove_file(project.0.path().join("change")).unwrap();
    project.write("helper.txt", "one");
    let restored = check_collections(&project, &config, &[], 1, 1);
    assert!(
        restored
            .findings()
            .contains(&"app.txt: known /one/b".into())
    );
}

#[test]
fn semantic_view_tracks_provider_and_binding_changes() {
    let (project, mut config, script) = cache_project();
    let read = |name: &str| fs::read_to_string(project.0.path().join(name)).unwrap();
    let run = |config: &Value, calls| check_collections(&project, config, &[], calls, 1);
    run(&config, 2);
    run(&config, 0);
    project.write("helper.txt", "two");
    run(&config, 2);
    config["semantic_views"]["server"]["options"]["prefix"] = json!("/new");
    run(&config, 2);
    config["semantic_views"]["server"]["roles"]["definition"]["files"] = json!(["app*.txt"]);
    run(&config, 1);
    for name in ["routes.json", "docs.json"] {
        let mut manifest: Value = serde_json::from_str(&read(name)).unwrap();
        manifest["view_schemas"]["site/operation@1"]["description"] = json!("Route");
        project.write(name, manifest.to_string());
    }
    run(&config, 2);
    project.write(
        "routes.mts",
        script
            .replace(
                "import { appendFileSync }",
                "import { appendFileSync, readFileSync }",
            )
            .replace(
                "declareDependencies({});",
                "declareDependencies({registry:readFileSync(member.root+'/registry','utf8')});",
            ),
    );
    for revision in ["v1", "v2", "v2"] {
        project.write("registry", revision);
        run(&config, 2);
    }
}

#[test]
fn semantic_view_crosses_processes_and_keeps_partial_evidence() {
    let (project, mut config, script) = operation_project();
    let run = |config: &Value| {
        project.write("omnicaliber.json", config.to_string());
        project.invoke_with_timeout(&["check", "--output-format", "json", "app.txt"])
    };
    let calls = project.0.path().join("calls");
    for bad in [json!("missing"), json!("routes/check")] {
        let mut invalid = config.clone();
        invalid["semantic_views"]["server"]["provider"] = bad;
        assert_eq!(run(&invalid).code, Some(2));
    }
    let mut invalid = config.clone();
    invalid["semantic_views"]["server"]["options"] = json!({});
    assert_eq!(run(&invalid).code, Some(2));
    let server = config["semantic_views"]["server"].to_string();
    let duplicate = config
        .to_string()
        .replace("\"server\":", &format!("\"server\":{server},\"server\":"));
    project.write("omnicaliber.json", duplicate);
    assert_eq!(
        project.invoke_with_timeout(&["check", "app.txt"]).code,
        Some(2)
    );
    assert!(!calls.exists());
    let full = run(&config);
    assert_eq!(full.code, Some(1), "{} {}", full.stderr, full.stdout);
    assert_eq!(full.findings().len(), 2);
    let count = || fs::read_to_string(&calls).unwrap().lines().count();
    assert_eq!(count(), 2);
    let report = full.report();
    let view =
        &report["file_sets"][1]["sets"]["definition"]["members"][0]["collection"]["semantic_view"];
    assert_eq!(view["provider"], "routes/read");
    assert_eq!(view["reused"], true);
    assert_eq!(view["spans"][0][0]["end"], 6);
    project.write("guide.txt", "GET /a");
    project.write("guide2.txt", "GET /b");
    let edited = run(&config);
    assert!(
        edited
            .findings()
            .contains(&"guide2.txt: undefined /api/b".into())
    );
    assert_eq!(count(), 5);
    project.write("app.txt", "GET /a\nGET dynamic\nBAD /b\nfail");
    let partial = run(&config);
    assert_eq!(partial.code, Some(2));
    assert_eq!(partial.findings(), ["app.txt: known /api/a"]);
    for reason in ["dynamic route", "provider failed", "invalid occurrence"] {
        assert!(
            partial.stdout.contains(reason),
            "{reason}: {}",
            partial.stdout
        );
    }
    assert_eq!(partial.report()["file_sets"][0]["withheld"], 1);
    project.write("app.txt", "GET /a");
    project.write(
        "routes.mts",
        script.replace("options.prefix+path", "'/new'+path"),
    );
    let changed = run(&config);
    assert!(changed.findings().contains(&"app.txt: known /new/a".into()));
    assert_ne!(
        report["file_sets"][0]["identity"],
        changed.report()["file_sets"][0]["identity"]
    );
    let binding = |pattern: &str| json!({"provider":"routes/read","options":{"prefix":"/api"},"roles":{"definition":{"files":[pattern]}}});
    config["semantic_views"]["alternate"] = binding("app.txt");
    config["semantic_views"]["alternate"]["options"]["prefix"] = json!("/other");
    config["rules"]["routes/check"]["sets"]["definition"]["view"] = json!("alternate");
    let additional_calls = |config: &Value| {
        let before = count();
        assert_eq!(run(config).code, Some(1));
        count() - before
    };
    assert_eq!(additional_calls(&config), 4);
    config["semantic_views"]["alternate"] = binding("app.txt");
    assert_eq!(additional_calls(&config), 3);
    config["semantic_views"]["alternate"] = binding("app*.txt");
    assert_eq!(additional_calls(&config), 4);
    config["semantic_views"]["server"]["roles"]["reference"] = json!({"files":["app.txt"]});
    assert_eq!(additional_calls(&config), 3);
}

#[test]
fn semantic_view_rejects_stale_and_out_of_bounds_occurrences_individually() {
    let project = Project::example();
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("project.json")).unwrap()).unwrap();
    let contract = manifest["rules"]["catalog"]["provides"].clone();
    project.write("read.json",json!({
        "id":"read","protocol":2,"version":"1.0.0","command":["python3","./read.py"],
        "view_schemas":manifest["view_schemas"],"rules":{"catalog":{"sets":{"manifests":{"requires":["source"]}},"provides":contract,"options_schema":{}}}
    }).to_string());
    project.write("read.py",common::worker("read",r#"def fact(snapshot,end):
    value = dict(ecosystem="npm",package="typescript",section="catalog",family="TS",constraint="*",version=None,pin_kind="other")
    return dict(value=dict(snapshot=snapshot,occurrence=value),location=dict(kind="source",span=dict(start=0,end=end)))
s = r['snapshot']
result = dict(facts=[fact(dict(s,digest='stale'),1),fact(s,99),fact(s,1)],errors=[])"#));
    let config = common::only(json!({
        "plugins":[{"manifest":"project.json","version":"1.0.0"},{"manifest":"read.json","version":"1.0.0"}],
        "semantic_views":{"tools":{"provider":"read/catalog","options":{},"roles":{"manifests":{"files":["deps.txt"]}}}},
        "rules":{"project/pin-browser-tools":{"sets":{"manifests":{"view":"tools"}}}}
    }));
    project.write("omnicaliber.json", config.to_string());
    project.write("deps.txt", "*");
    let check = || project.invoke_with_timeout(&["check", "--output-format", "json", "deps.txt"]);
    let run = check();
    assert_eq!(run.code, Some(2));
    assert_eq!(run.findings().len(), 1);
    assert!(run.stdout.contains("stale occurrence snapshot"));
    assert!(run.stdout.contains("source span"));
    manifest["view_schemas"]["npm/dependencies@1"] = json!({});
    project.write("project.json", manifest.to_string());
    assert!(check().stderr.contains("incompatible provider"));
}

#[test]
fn semantic_view_catalog_feeds_both_package_rules() {
    let project = Project::example();
    let binding = json!({"view":"tools"});
    project.configure_all(&json!({
        "semantic_views":{"tools":{"provider":"project/catalog","options":{"families":{
            "typescript":"TypeScript","playwright":"Playwright","@playwright/test":"Playwright"
        }},"roles":{"manifests":{"files":["tools.pins"]}}}},
        "rules":{
            "project/pin-browser-tools":{"sets":{"manifests":binding}},
            "project/align-browser-tools":{"sets":{"manifests":binding}}
        }
    }));
    project.write(
        "tools.pins",
        "typescript ^1\nplaywright 1.2.3\n@playwright/test 1.2.4\n",
    );
    let run = project.invoke_with_timeout(&["check", "--output-format", "json", "tools.pins"]);
    assert_eq!(run.code, Some(2), "{} {}", run.stderr, run.stdout);
    assert_eq!(run.findings().len(), 2, "{}", run.stdout);
    assert!(run.stdout.contains("Playwright pins differ"));
    assert!(run.stdout.contains("Pin typescript"));
}

#[test]
fn semantic_view_verifies_a_longer_pin_on_a_focused_rerun() {
    let project = Project::example();
    let settings = json!({"sets":{"manifests":{"view":"tools"}}});
    project.configure_all(&json!({
        "semantic_views":{"tools":{"provider":"project/dependencies","options":{
            "families":{"typescript":"TypeScript"}
        },"roles":{"manifests":{"files":["package.json"]}}}},
        "rules":{"project/align-browser-tools":settings,"project/pin-browser-tools":settings}
    }));
    project.write("package.json", r#"{"dependencies":{"typescript":"^7"}}"#);
    let before =
        project.invoke_with_timeout(&["check", "--save-run", "before.run", "package.json"]);
    assert_eq!(before.code, Some(2), "{}", before.stderr);
    project.write(
        "package.json",
        r#"{"dependencies":{"typescript":"7.0.10"}}"#,
    );
    let after = project.invoke_with_timeout(&[
        "check",
        "--rule",
        "project/pin-browser-tools",
        "--save-run",
        "after.run",
        "package.json",
    ]);
    assert_eq!(after.code, Some(0), "{}", after.stderr);
    let diff = project
        .invoke_with_timeout(&[
            "run-diff",
            "before.run",
            "after.run",
            "--output-format",
            "json",
        ])
        .report();
    assert_eq!(diff["counts"]["resolved"], 1, "{diff}");
}

#[test]
fn baseline_usage_requires_the_same_complete_set() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        r"
if r['operation'] == 'collect':
    if 'broken' in r['source']:
        raise RuntimeError('collection failed')
    result = {'facts': []}
    if 'bad' in r['source']:
        result['facts'].append({'value': 'bad', 'location': {'kind': 'source', 'span': {'start': 0, 'end': 3}}})
else:
    files = r['sets']['all']['files']
    subjects = [f['path'] for f in files]
    if not files[0]['facts']:
        subjects.reverse()
    result = {'subjects': subjects, 'targets_examined': len(files), 'findings': [
        {'message': 'bad label', 'subject': f['path'], 'primary': {'kind': 'file', 'path': f['path']}}
        for f in files if f['facts']]}
result['dependencies'] = {'values': {}}
",
    );
    let fixed = ["a.md", "b.md", "c.md"];
    for path in fixed.into_iter().chain(["control.md"]) {
        project.write(path, "bad");
    }
    project.write("peer.md", "ok");
    let written = project.run(&["--write-baseline", "baseline.json", "."]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let file = project.0.path().join("baseline.json");
    let original = fs::read(&file).unwrap();
    let baseline: Value = serde_json::from_slice(&original).unwrap();
    for path in fixed {
        project.write(path, "ok");
    }
    let args = ["--baseline", "baseline.json", "."];
    let text = project.run(&args);
    assert_eq!(text.code, Some(0), "{}", text.stderr);
    assert_eq!(
        text.stderr.matches("baseline unused").count(),
        3,
        "{}",
        text.stderr
    );
    let focused = project.run(&["--baseline", "baseline.json", "a.md"]);
    assert_eq!(focused.code, Some(0), "{}", focused.stderr);
    assert!(
        focused
            .stderr
            .contains("baseline unused: b.md: project/check")
    );
    for target in [".", "a.md"] {
        let checked = project.json(&["--baseline", "baseline.json", target]);
        assert_eq!(checked.code, Some(0), "{}", checked.stderr);
        assert_eq!(checked.findings(), [""; 0]);
        let report = checked.report();
        let rows = report["baseline_usage"].as_array().unwrap();
        assert_eq!(rows.len(), 3, "{rows:?}");
        for (row, path) in rows.iter().zip(fixed) {
            let id = &baseline["entries"][path]["accepted"][0];
            assert_eq!(row["state"], "unused", "{row}");
            assert_eq!(row["rule"], "project/check");
            assert_eq!(row["path"], path);
            assert_eq!(row["occurrence"], *id);
            assert!(
                text.stderr
                    .contains(&format!("{path}: project/check [{}]", id.as_str().unwrap()))
            );
        }
    }
    fs::remove_file(project.0.path().join("b.md")).unwrap();
    let partial = project.json(&["--baseline", "baseline.json", "a.md"]);
    assert_eq!(partial.code, Some(0), "{}", partial.stderr);
    let report = partial.report();
    let rows = &report["baseline_usage"];
    assert_eq!(rows[1]["path"], "b.md");
    assert_eq!(rows[1]["state"], "unassessed");
    assert_eq!(rows[1]["reason"], "path unchecked in this run");
    assert_eq!(rows[2]["path"], "c.md");
    assert_eq!(
        rows[2]["reason"],
        "file-set coverage or dependencies changed or incomplete"
    );
    project.write("b.md", "ok");
    fs::remove_file(project.0.path().join("peer.md")).unwrap();
    for (status, peer) in [(0, None), (2, Some("broken"))] {
        if let Some(source) = peer {
            project.write("peer.md", source);
        }
        let checked = project.json(&args);
        assert_eq!(checked.code, Some(status), "{}", checked.stderr);
        let report = checked.report();
        let rows = report["baseline_usage"].as_array().unwrap();
        assert!(
            rows.len() >= 3 && rows.iter().all(|row| row["state"] == "unassessed"),
            "{rows:?}"
        );
    }
    assert_eq!(original, fs::read(file).unwrap());
}

#[test]
fn baseline_usage_preserves_ambiguity_and_unchecked_paths() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    project.configure(&json!({"omnicaliber/no-em-dash":{"severity":"error"}}));
    project.write("a.md", "Same — text.\n\nSame — text.\n");
    project.write("b.md", "Old — text.\n");
    project.write("c.md", "Old — text.\n");
    let written = project.run(&["--write-baseline", "baseline.json", "."]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    project.write("a.md", "Same — text.\n");
    project.write("b.md", "Fixed.\n");
    let checked = project.json(&[
        "--baseline",
        "baseline.json",
        "--pre-commit",
        "--",
        "a.md",
        "b.md",
    ]);
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    assert_eq!(checked.findings().len(), 1);
    let report = checked.report();
    let rows = report["baseline_usage"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{rows:?}");
    for row in &rows[..2] {
        assert_eq!(row["reason"], "ambiguous correspondence", "{row}");
    }
    assert_eq!(rows[2]["state"], "unused", "{rows:?}");
    assert_eq!(rows[3]["state"], "unassessed");
    assert_eq!(rows[3]["reason"], "path unchecked in this run");
    let text = project.run(&["--baseline", "baseline.json", "a.md", "b.md"]);
    assert_eq!(text.code, Some(1));
    assert_eq!(text.stderr.matches("ambiguous correspondence").count(), 2);
    assert!(text.stderr.contains("baseline unused: b.md"));
    assert!(text.stderr.contains("1 entry on unchecked paths"));
    project.configure(&json!({"omnicaliber/repeated-sentence":{}}));
    let filtered = project.json(&["--baseline", "baseline.json", "b.md"]);
    assert_eq!(
        filtered.report()["baseline_usage"][2]["state"],
        "unassessed"
    );
}

#[test]
fn baseline_usage_summarizes_only_unchecked_entries_in_focused_text() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    project.configure(&json!({"omnicaliber/no-em-dash":{"severity":"error"}}));
    project.write("a.md", "First — label.\n\nSecond — label.\n");
    project.write("b.md", "Another — label.\n");
    project.write("README.md", "Accepted — label.\n");
    let written = project.run(&["--write-baseline", "baseline.json", "."]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);

    let args = [
        "--baseline",
        "baseline.json",
        "--pre-commit",
        "--",
        "README.md",
    ];
    for flags in [&[][..], &["--quiet"]] {
        let text = project.run(&[flags, &args].concat());
        assert_eq!(text.code, Some(0), "{}", text.stderr);
        assert_eq!(text.stderr.matches("baseline unassessed").count(), 1);
        assert!(
            text.stderr.contains("3 entries on unchecked paths"),
            "{}",
            text.stderr
        );
    }
    let verbose = project.run(&[&["--verbose"][..], &args].concat());
    assert_eq!(
        verbose.stderr.matches("path unchecked in this run").count(),
        3
    );
    let saved = project.run(&[&["--save-run", "saved.json"][..], &args].concat());
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let stored: Value =
        serde_json::from_slice(&fs::read(project.0.path().join("saved.json")).unwrap()).unwrap();
    let checked = project.json(&args);
    assert_eq!(checked.code, Some(0));
    assert!(!checked.stderr.contains("baseline unassessed"));
    let report = checked.report();
    let rows = &report["baseline_usage"];
    assert_eq!(stored["baseline_usage"], *rows);
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert!(
        rows.as_array().unwrap().iter().all(
            |row| row["state"] == "unassessed" && row["reason"] == "path unchecked in this run"
        )
    );

    project.write("package.json", "{}");
    let warning = project.run(&["--baseline", "baseline.json", "README.md", "package.json"]);
    assert!(
        warning
            .stderr
            .contains("package.json: no content rule applies"),
        "{}",
        warning.stderr
    );
    assert!(warning.stderr.contains("3 entries on unchecked paths"));

    fs::remove_file(project.0.path().join("b.md")).unwrap();
    let full = project.run(&["--baseline", "baseline.json", "."]);
    assert_eq!(full.code, Some(0), "{}", full.stderr);
    assert!(full.stderr.contains("baseline unassessed: b.md"));
    assert!(full.stderr.contains("path unchecked in this run"));
    let full = project.json(&["--baseline", "baseline.json", "."]);
    assert_eq!(full.report()["baseline_usage"], json!([rows[2]]));
}

#[test]
fn baseline_usage_cannot_confirm_a_variable_model_judgment() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        r"
f = r['inputs']['outline']
result = {'inputs': {'outline': {k:f[k] for k in ('identity','capability','snapshot')}}, 'findings': []}
if not pathlib.Path('changed').exists():
    result['findings'].append({'message':'judgment','facts':[{'input':'outline','identity':f['identity'],'fact':f['headings'][0]['id']}]})
",
    );
    project.write("project.json",json!({
        "protocol":2,"id":"project","version":"1.0.0","command":["python3","./worker.py"],
        "rules":{"check":{"requires":["omnicaliber/fact-inputs@1"],"inputs":{"outline":{"capability":"omnicaliber/headings@1"}},"services":["omnicaliber/decisions@1"],"options_schema":{"type":"object"}}}
    }).to_string());
    project.configure(&json!({"project/check":{}}));
    project.write("a.md", "# Bad.\n");
    project.write(
        "budget.json",
        r#"{"source":"test","budget_usd":0,"models":{"typesafe/jev-1.14":{"per_request":0.001,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":100}}}"#,
    );
    let check = |mode| {
        let mut command = project.command(&[
            mode,
            "baseline.json",
            "--output-format",
            "json",
            "--budget",
            "budget.json",
            "a.md",
        ]);
        command.env("OPENROUTER_API_KEY", "unused");
        let output = finish(command);
        assert_eq!(output.code, Some(0), "{}", output.stderr);
        output.report()
    };
    check("--write-baseline");
    project.write("changed", "");
    let report = check("--baseline");
    assert_eq!(
        report["baseline_usage"][0]["reason"], "model judgments can vary",
        "{report}"
    );
}

#[test]
fn project_policy_runs_one_comparison_for_multiple_checked_members() {
    let project = moto();
    project.write("starts", "");
    let files: Vec<_> = PINS.iter().enumerate().map(|(i,path)| {
        json!({"path":path,"text":if i == 1 { "moto: 5.2.4" } else { "moto: 5.2.7" }})
    }).collect();
    project.write(
        "suite.json",
        json!({"config":"omnicaliber.json","cases":[{
            "name":"pins","check":[PINS[0],PINS[1]],"files":files,
            "expect":[{"path":PINS[0],"rule":"project/check","lines":[1]}]
        }]})
        .to_string(),
    );
    let outcome = project.invoke_with_timeout(&["test", "suite.json"]);
    assert_eq!(outcome.code, Some(0), "{}", outcome.stderr);
    assert_eq!(
        fs::read_to_string(project.0.path().join("starts")).unwrap(),
        "compare\n"
    );
}

#[test]
fn project_policy_requires_evidence_at_the_asserted_scope() {
    let project = Project::with_worker(
        &["source"],
        &["a.txt", ".htaccess"],
        r"
if r['operation'] == 'collect':
    result = {'facts': []}
else:
    import json
    result = json.loads(pathlib.Path('comparison.json').read_text())
",
    );
    let run =
        |comparison: Value, expect: Value, code| {
            project.write("comparison.json", comparison.to_string());
            project.write("suite.json", json!({"config":"omnicaliber.json","cases":[{
            "name":"clean","check":["a.txt",".htaccess"],
            "files":[{"path":"a.txt","text":"hello"},{"path":".htaccess","text":"Options All"}],
            "expect":[expect]
        }]}).to_string());
            let result = project.invoke_with_timeout(&["test", "suite.json"]);
            assert_eq!(result.code, Some(code), "{}", result.stderr);
            result.stderr
        };
    let member = |path: &str| json!({"path":path,"rule":"project/check","lines":[]});
    let group = json!({"rule":"project/check","clean_comparison":true});
    let aggregate = json!({"findings":[],"targets_examined":1});
    run(aggregate.clone(), group.clone(), 0);
    for path in ["a.txt", ".htaccess"] {
        let error = run(aggregate.clone(), member(path), 1);
        assert!(
            error.contains("examined_files") && error.contains("clean_comparison"),
            "{error}"
        );
        let covered = json!({"findings":[],"targets_examined":1,"examined_files":[path]});
        run(covered, member(path), 0);
    }
    let mut partial = json!({"findings":[],"targets_examined":1,"examined_files":["a.txt"]});
    run(partial.clone(), member(".htaccess"), 1);
    partial["errors"] = json!(["comparison interrupted"]);
    for assertion in [member("a.txt"), group.clone()] {
        let log = run(partial.clone(), assertion.clone(), 2);
        assert!(
            log.contains("UNASSESSED") && log.contains("comparison interrupted"),
            "{log}"
        );
        run(json!({"findings":[],"targets_examined":0}), assertion, 1);
    }
    let mixed = json!({"targets_examined":1,"examined_files":["a.txt",".htaccess"],
        "findings":[{"message":"bad directive","primary":{"kind":"file","path":".htaccess"}}]});
    run(mixed.clone(), member("a.txt"), 0);
    assert!(run(mixed, group.clone(), 1).contains("bad directive"));
    for invalid in [
        json!({"findings":[],"targets_examined":0,"examined_files":["a.txt"]}),
        json!({"findings":[],"targets_examined":1,"examined_files":["unknown"]}),
        json!({"findings":[],"targets_examined":1,"examined_files":null}),
    ] {
        assert!(run(invalid, group.clone(), 2).contains("examined_files"));
    }
    run(
        aggregate,
        json!({"path":"a.txt","rule":"project/check","clean_comparison":true}),
        2,
    );
}
