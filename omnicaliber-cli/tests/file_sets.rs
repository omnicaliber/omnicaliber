//! Rules that compare files: the acceptance cases of ADR 0064 on each host.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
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
        self.write("omnicaliber.json", config.to_string());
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
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.current_dir(self.0.path()).args(args);
        command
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
    assert!(failure.contains("JSONDecodeError"), "{failure}");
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
        failure.contains("ci/guide.pdf: needs a text file"),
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
    result = {'findings': [{'message': line, 'primary': at} for line in lines]}
";

#[test]
fn a_set_without_facts_is_still_compared() {
    let project = Project::with_worker(&["source"], &["*.md"], MESSAGES);
    project.write("a.md", "One.\n");
    project.write("b.md", "Two.\n");
    project.write("messages.txt", "nothing here");
    let run = project.json(&["b.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.findings(), ["a.md: nothing here"]);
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
fn a_run_without_a_member_skips_the_rule() {
    let project = Project::example();
    project.write("readme.md", "Text.\n");
    let skipped = project.json(&["readme.md"]);
    assert_eq!(skipped.code, Some(0), "{}", skipped.stderr);
    let expected = format!(
        "readme.md: skipped {ACTIONS}: checks sets of files, and this run has none of them"
    );
    assert!(skipped.stderr.contains(&expected), "{}", skipped.stderr);
    let report = skipped.report();
    assert_eq!(report["artifacts"][0]["skipped"][0]["rule"], ACTIONS);
    assert!(report["file_sets"].is_null(), "{report}");

    project.configure_all(&json!({"exclude": ["readme.md"], "rules": {
        ACTIONS: {"sets": {"workflows": {"files": ["ci/*.yml"]}}}
    }}));
    let unchecked = project.json(&["--force-exclude", "readme.md"]);
    assert_eq!(unchecked.code, Some(0), "{}", unchecked.stderr);
    let expected = format!("skipped {ACTIONS}: checks sets of files");
    assert!(unchecked.stderr.contains(&expected), "{}", unchecked.stderr);

    let named = project.run(&["--rule", ACTIONS, "readme.md"]);
    assert_eq!(named.code, Some(2), "{}", named.stdout);
    assert!(named.stderr.contains(ACTIONS), "{}", named.stderr);
    let mut command = project.command(&["--format", "yaml", "-"]);
    command.stdin(Stdio::null());
    assert_eq!(finish(command).code, Some(0));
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
    project.write("ci/a.unknown", "uses: actions/checkout@v5\n");
    let rule = json!({"sets": {"workflows": {"files": ["ci/*"]}}});
    project.configure_all(&json!({"exclude": ["ci/a.yml"], "rules": {ACTIONS: rule}}));
    let expected = [format!("ci/c.yml: {MISMATCH}")];
    // No file is left to check on its own.
    let forced = project.json(&["--force-exclude", "ci/a.yml"]);
    assert_eq!(forced.code, Some(1), "{}", forced.stderr);
    assert_eq!(forced.findings(), expected);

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
fn planning_and_describe_show_the_sets_without_starting_the_worker() {
    let project = Project::with_worker(
        &["source"],
        &["*.md"],
        "pathlib.Path('ran').touch()\nresult = {}",
    );
    project.write("a.md", "One.\n");
    let budget = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/budget.json5");
    let plan = project.run(&["--plan", "--budget", budget.to_str().unwrap(), "a.md"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    let set = &plan.report()["file_sets"][0]["sets"]["all"];
    assert_eq!(set["files"], json!(["*.md"]), "{}", plan.stdout);
    assert_eq!(set["members"][0]["path"], "a.md");

    let described = project.run(&["describe", "a.md"]).report();
    let rule = &described["files"][0]["rules"][0];
    assert_eq!(rule["id"], "project/check", "{described}");
    assert_eq!(rule["locality"], "project");
    assert_eq!(rule["sets"]["all"]["files"], json!(["*.md"]));
    assert!(!project.0.path().join("ran").exists());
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
            "files must not be empty",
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
    let case = |name: &str, text: &str, expect: &Value| json!({"name": name, "path": "ci/c.yml", "text": text, "expect": expect});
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
        json!({"config": "omnicaliber.json", "rule": ACTIONS, "cases": cases}).to_string(),
    );
    let run = project.run(&["plugins", "test", "cases.json"]);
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

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a command and collect the JSON documents that it prints.
fn stream(mut command: Command) -> (Running, Receiver<Value>) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        for value in serde_json::Deserializer::from_reader(output).into_iter::<Value>() {
            if sender.send(value.unwrap()).is_err() {
                break;
            }
        }
    });
    (Running(child), receiver)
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

struct Server {
    running: Running,
    output: Receiver<Value>,
    id: u64,
}

impl Server {
    fn start(project: &Project) -> Self {
        let root = project.0.path().to_str().unwrap();
        let mut command =
            project.command(&["mcp", "--root", root, "--allow-config-commands", root]);
        // The server must not depend on where it starts.
        command.current_dir(std::env::temp_dir());
        let (running, output) = stream(command);
        let mut server = Self {
            running,
            output,
            id: 0,
        };
        server.request(
            "initialize",
            &json!({"protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}),
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        server
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.running.0.stdin.as_mut().unwrap(), "{value}").unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let value = self.output.recv_timeout(Duration::from_secs(60)).unwrap();
            if value["id"] == self.id {
                return value["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.request("tools/call", &json!({"name": tool, "arguments": arguments}));
        assert_ne!(result["isError"], true, "{result}");
        result["structuredContent"].clone()
    }
}

#[test]
fn the_server_gives_the_findings_of_the_command_line() {
    let project = Project::example();
    project.write("readme.md", "Text.\n");
    let mut server = Server::start(&project);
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
    let mut server = Server::start(&project);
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
    project.configure(&json!({ACTIONS: {"sets": {"workflows": {"files": ["ci/*"]}}}}));
    project.write("ci/c.yml", workflow("actions/checkout@v5"));
    project.write("ci/d.unknown", workflow("actions/checkout@v4"));
    let expected = [format!("ci/d.unknown: {MISMATCH}")];
    let command = project.json(&["ci/d.unknown"]);
    assert_eq!(command.findings(), expected, "{}", command.stderr);
    let mut server = Server::start(&project);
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
