//! Worker rules in the main command: one run, one report, and one exit status
//! for built-in and worker rules (ADR 0058).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

/// Reports each `bad` in the prose it receives, and logs each start.
const FLAG_BAD: &str = "
open('started', 'a').write(r['export'] + '\\n')
text = r['prose']['text']
found = [i for i in range(len(text)) if text.startswith('bad', i)]
span = lambda i: {'start': len(text[:i].encode()), 'end': len(text[:i + 3].encode())}
result = {'findings': [{'message': 'bad word', 'location': {'kind': 'prose', 'span': span(i)}} for i in found]}
";

/// Finds nothing. Echoes the facts that a rule with declared inputs received.
const FIND_NOTHING: &str = "
result = {'findings': []}
if 'inputs' in r:
    keys = ('identity', 'capability', 'snapshot')
    result['inputs'] = {name: {key: facts[key] for key in keys} for name, facts in r['inputs'].items()}
";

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
    /// The rules that reported findings, in report order.
    fn rules(&self) -> Vec<String> {
        self.report()["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|artifact| artifact["findings"].as_array().unwrap().clone())
            .map(|finding| finding["rule_id"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Project {
    fn new(config: &Value, worker: &str) -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        let mut base = json!({
            "plugins": [{"manifest": "plugin.json", "version": "1.0.0"}],
            "rules": {"team/check": {}},
        });
        for (key, value) in config.as_object().unwrap() {
            base[key] = value.clone();
        }
        project.write("omnicaliber.json", &common::only(base).to_string());
        let options = json!({"type": "object", "additionalProperties": false});
        project.write(
            "plugin.json",
            &json!({
                "protocol": 2, "id": "team", "version": "1.0.0",
                "command": ["python3", "./worker.py"],
                "rules": {
                    "tree": {"requires": ["source", "markdown_tree@1"], "options_schema": options},
                    "outline": {"requires": ["source", "markdown_tree@1"], "options_schema": options},
                    "pages": {"sets":{"pages":{"requires":["source","markdown_tree@1"]}}, "options_schema":options},
                    "vendor": {"requires": ["source", "comment_spans"], "options_schema": options},
                    "code": {"requires": ["source"], "options_schema": options},
                    "count": {"requires": ["source"], "options_schema": options},
                    "check": {"requires": ["prose"], "options_schema": options},
                    "fields": {
                        "requires": ["omnicaliber/fact-inputs@1"],
                        "inputs": {"value": {
                            "capability": "omnicaliber/structured-fields@1",
                            "fields": {"name": "$.name"},
                        }},
                        "options_schema": options,
                    },
                    "comments": {
                        "requires": ["omnicaliber/fact-inputs@1"],
                        "inputs": {"code": {"capability": "omnicaliber/code-comments@1"}},
                        "options_schema": options,
                    },
                    "mapped": {
                        "requires": ["omnicaliber/fact-inputs@1"],
                        "inputs": {"text": {"capability": "omnicaliber/mapped-prose@1"}},
                        "options_schema": options,
                    },
                    "terms": {
                        "requires": ["omnicaliber/fact-inputs@1"],
                        "inputs": {"terms": {
                            "capability": "omnicaliber/headings@1", "source": "terms",
                        }},
                        "options_schema": options,
                    },
                    "model": {
                        "requires": ["omnicaliber/plan-inputs@1"],
                        "services": ["omnicaliber/decisions@1"],
                        "options_schema": options,
                    },
                },
                "adapters": {"notes": {"provides": ["prose"], "options_schema": {"type": "object"}}},
                "reporters": {"summary": {"type": "object"}},
            })
            .to_string(),
        );
        project.worker(worker);
        project
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
    fn write(&self, path: &str, text: &str) {
        fs::write(self.path().join(path), text).unwrap();
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path().join(path)).unwrap_or_default()
    }
    fn worker(&self, body: &str) {
        self.write("worker.py", &common::worker("team", body));
    }
    fn run(&self, args: &[&str]) -> Run {
        self.invoke(&[&["check"][..], args].concat())
    }

    fn invoke(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(self.path())
            .env_remove("OPENROUTER_API_KEY")
            .args(args)
            .output()
            .unwrap();
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
    fn json(&self, files: &[&str]) -> Run {
        self.run(&[&["--output-format", "json"], files].concat())
    }
}

fn both_rules() -> Value {
    json!({"rules": {"team/check": {}, "omnicaliber/no-em-dash": {}}})
}

#[test]
fn rule_coverage_does_not_repeat_worker_calls() {
    let project = Project::new(&both_rules(), FLAG_BAD);
    project.write("a.md", "Clean text.");
    let run = project.json(&["--rule-coverage", "a.md"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let rows = &run.report()["rule_coverage"];
    assert_eq!(rows["team/check"]["status"], "unknown");
    assert_eq!(rows["team/check"]["completed"], 1);
    assert_eq!(project.read("started").lines().count(), 1);
}

#[test]
fn audit_distinguishes_skipped_rules_from_partial_coverage() {
    let project = Project::new(
        &json!({"rules":{"team/fields":{}, "team/code":{}}}),
        FIND_NOTHING,
    );
    project.write("a.txt", "one");
    project.write("b.json", r#"{"name":"two"}"#);
    let ordinary = project.json(&["--rule-coverage", "a.txt"]);
    assert_eq!(ordinary.code, Some(0), "{}", ordinary.stderr);
    assert!(
        ordinary.report()["rule_coverage"]["team/fields"]["advice"]
            .as_str()
            .unwrap()
            .contains("--rule")
    );
    let audit = ["--error-on", "ineligible-rule", "a.txt"];
    let failed = project.json(&audit);
    assert_eq!(failed.code, Some(2), "{}", failed.stderr);
    let command = &failed.report()["command"];
    assert_eq!(command["outcome"], "failed");
    let note = &command["notifications"][0];
    assert_eq!(note["kind"], "rule_coverage");
    assert_eq!(note["rule"], "team/fields");
    assert_eq!(note["requirement"], "eligible_input");
    let text = project.run(&audit);
    assert!(
        text.stderr.contains("team/fields: no eligible input") && text.stderr.contains("--rule"),
        "{}",
        text.stderr
    );
    let mixed = ["--error-on", "ineligible-rule", "a.txt", "b.json"];
    let partial = project.run(&mixed);
    assert_eq!(partial.code, Some(0), "{}", partial.stderr);
    let strict = project.run(&["--require-complete", "team/fields", "a.txt", "b.json"]);
    assert_eq!(strict.code, Some(2));
    assert!(
        strict.stderr.contains("completed on 1 of 2"),
        "{}",
        strict.stderr
    );
}

#[test]
fn worker_minimum_uses_reported_counts_across_the_run() {
    let project = Project::new(
        &json!({"rules":{"team/count":{}}}),
        &format!(
            "{FIND_NOTHING}
if r['source'] != 'missing': result['targets_examined'] = int(r['source'])"
        ),
    );
    for (name, value) in [
        ("a.txt", "0"),
        ("b.txt", "missing"),
        ("c.txt", "2"),
        ("d.txt", "3"),
    ] {
        project.write(name, value);
    }
    for (name, reason) in [("a.txt", "a count of 0"), ("b.txt", "no count")] {
        assert_eq!(
            project
                .run(&["--require-complete", "team/count", name])
                .code,
            Some(0)
        );
        let failed = project.run(&["--min-worker-targets", "team/count=1", name]);
        assert_eq!(failed.code, Some(2));
        assert!(failed.stderr.contains(reason), "{}", failed.stderr);
    }
    let run = project.json(&[
        "--rule-coverage",
        "--require-complete",
        "team/count",
        "--min-worker-targets",
        "team/count=5",
        "a.txt",
        "b.txt",
        "c.txt",
        "d.txt",
    ]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        run.report()["rule_coverage"]["team/count"]["status"],
        "unknown"
    );
    let failed = project.json(&["--min-worker-targets", "team/count=6", "c.txt", "d.txt"]);
    assert_eq!(failed.code, Some(2));
    assert_eq!(
        failed.report()["command"]["notifications"][0]["requirement"],
        "worker_targets"
    );
    let absent = project.run(&["--require-complete", "team/absent", "c.txt"]);
    assert_eq!(absent.code, Some(2));
}

#[test]
fn worker_counts_survive_partial_failure_and_saving() {
    let worker = format!(
        "{FIND_NOTHING}
if r['export'] == 'count':
    result['targets_examined'] = 0 if r['source'] == 'alpha' else 3
elif r['export'] == 'code':
    result['findings'] = [{{'message': 'keep', 'location': {{'kind': 'file'}}}}]
    if r['source'] == 'alpha':
        result['targets_examined'] = -1
    else:
        result['errors'] = ['partial document check']
elif r['export'] == 'mapped' and r['inputs']['text']['segments'][0]['text'] == 'alpha':
    result.update(targets_examined=2, errors=['partial'])
"
    );
    let project = Project::new(
        &json!({"rules":{"team/count":{}, "team/code":{}, "team/mapped":{}, "team/fields":{}}}),
        &worker,
    );
    project.write("a.txt", "alpha");
    project.write("b.txt", "beta");
    let run = project.json(&[
        "--rule-coverage",
        "--require-complete",
        "team/code",
        "--save-run",
        "saved.json",
        "a.txt",
        "b.txt",
    ]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    let report = run.report();
    let saved: Value = serde_json::from_str(&project.read("saved.json")).unwrap();
    assert!(
        run.stderr.contains("team/code: completed on 0 of 2"),
        "{}",
        run.stderr
    );
    let rows = &report["rule_coverage"];
    assert_eq!(saved["rule_coverage"], *rows);
    assert_eq!(
        rows["team/count"]["worker_targets"],
        json!({"examined":3,"reports":2,"zero_reports":1})
    );
    assert_eq!(rows["team/count"]["status"], "unknown");
    assert_eq!(rows["team/code"]["incomplete"], 2);
    assert!(rows["team/code"].get("worker_targets").is_none());
    assert_eq!(rows["team/fields"]["skipped"], 2);
    assert_eq!(rows["team/mapped"]["incomplete"], 1, "{report}");
    assert_eq!(rows["team/mapped"]["completed"], 1);
    assert_eq!(rows["team/mapped"]["worker_targets"]["reports"], 1);
    assert_eq!(saved["artifacts"][0]["worker_targets"]["team/count"], 0);
    assert_eq!(saved["artifacts"][0]["worker_targets"]["team/mapped"], 2);
    assert!(
        saved["artifacts"][1]["worker_targets"]
            .get("team/mapped")
            .is_none()
    );
    assert!(saved.to_string().contains("targets_examined must"));
    assert!(saved.to_string().contains("partial document check"));
    assert_eq!(run.rules(), ["team/code", "team/code"]);
    let quiet = project.json(&["--save-run", "quiet.json", "a.txt"]);
    assert!(quiet.report().get("rule_coverage").is_none());
    let quiet_saved: Value = serde_json::from_str(&project.read("quiet.json")).unwrap();
    assert_eq!(
        quiet_saved["rule_coverage"]["team/count"]["worker_targets"]["examined"],
        0
    );
    let text = project.run(&["--rule-coverage", "a.txt"]);
    assert!(
        text.stderr.contains("Worker reported 0 targets"),
        "{}",
        text.stderr
    );
}

#[test]
fn one_report_holds_built_in_and_worker_findings() {
    let project = Project::new(&both_rules(), FLAG_BAD);
    project.write("a.md", "A bad word \u{2014} here.\n");
    let run = project.json(&["a.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let report = run.report();
    let artifacts = report["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0]["path"], "a.md");
    assert_eq!(artifacts[0]["completed"].as_array().unwrap().len(), 2);
    let mut rules = run.rules();
    rules.sort();
    assert_eq!(rules, ["omnicaliber/no-em-dash", "team/check"]);

    // One baseline accepts both, on the same evidence.
    let written = project.run(&["--write-baseline", "accepted.json", "a.md"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let accepted = project.run(&["--baseline", "accepted.json", "a.md"]);
    assert_eq!(accepted.code, Some(0), "{}", accepted.stdout);
}

#[test]
fn a_failed_worker_keeps_built_in_findings_and_fails_the_run() {
    for (body, expected) in [
        ("sys.exit('worker broke')", "worker broke"),
        (
            "result = {'findings': 'none'}",
            "a findings array is required",
        ),
        // Serde reads a list as a struct's fields in order.
        (
            "result = [[{'message': 'm', 'span': {'start': 0, 'end': 3}}]]",
            "a findings array is required",
        ),
    ] {
        let project = Project::new(&both_rules(), body);
        project.write("a.md", "One \u{2014} two.\n");
        let run = project.json(&["a.md"]);
        assert_eq!(run.code, Some(2));
        assert_eq!(run.rules(), ["omnicaliber/no-em-dash"]);
        assert!(run.stderr.contains(expected), "{}", run.stderr);
    }
}

#[test]
fn an_invalid_worker_finding_keeps_its_valid_siblings() {
    let project = Project::new(
        &json!({}),
        "
fix = {'safety': 'safe', 'edits': [{'span': {'start': 0, 'end': 3}, 'replacement': 'new'}]}
result = {'findings': [
    {'message': 'first', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 3}}, 'fix': fix},
    {'message': 'empty', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 0}}},
    {'message': 'no location'},
    {'location': {'kind': 'prose', 'span': {'start': 0, 'end': 3}}},
    {'message': 'x' * 101, 'location': {'kind': 'prose', 'span': {'start': 3, 'end': 1}}},
    {'message': 'last', 'location': {'kind': 'prose', 'span': {'start': 4, 'end': 8}}},
]}",
    );
    project.write("a.md", "Some text.\n");
    let run = project.json(&["a.md"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    let report = run.report();
    let artifact = &report["artifacts"][0];
    let messages = |key: &str| -> Vec<String> {
        let items = artifact[key].as_array().unwrap().iter();
        items
            .map(|item| item["message"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(messages("findings"), ["first", "last"]);
    assert_eq!(
        messages("failures"),
        [
            "findings[1] (\"empty\"): invalid prose range",
            "findings[2] (\"no location\"): missing field `location`",
            "findings[3]: missing field `message`",
            &format!(
                "findings[4] (\"{}\"...): invalid prose range",
                "x".repeat(100)
            ),
        ]
    );
    assert_eq!(artifact["completed"], json!([]));

    let text = project.run(&["a.md"]);
    assert_eq!(text.code, Some(2));
    assert!(
        text.stdout.contains("first")
            && text
                .stderr
                .contains("a.md: team/check: findings[1] (\"empty\")"),
        "{}{}",
        text.stdout,
        text.stderr
    );

    // An incomplete check changes nothing, even where a valid finding has a fix.
    let fixed = project.run(&["--fix", "a.md"]);
    assert_eq!(fixed.code, Some(2));
    assert_eq!(project.read("a.md"), "Some text.\n");
    assert!(
        fixed.stderr.contains("a.md: team/check: findings[1]"),
        "{}",
        fixed.stderr
    );
}

#[test]
fn built_in_rules_read_the_snapshot_that_the_worker_read() {
    let project = Project::new(
        &both_rules(),
        "pathlib.Path('a.md').write_text('rewritten \u{2014} text')\nresult = {'findings': []}",
    );
    project.write("a.md", "Plain text.\n");
    let run = project.json(&["a.md"]);
    assert_eq!(run.code, Some(0), "{}", run.stdout);
    assert!(project.read("a.md").contains("rewritten"));
}

#[test]
fn directives_hide_worker_findings_and_count_as_used() {
    let config = json!({"rules": {"team/check": {}, "omnicaliber/unused-suppression": {}}});
    let named = "<!-- omnicaliber-disable-next-line team/check -->\n";
    let bare = "<!-- omnicaliber-disable-next-line -->\n";
    for directive in [named, bare] {
        for (file, text) in [
            ("a.md", format!("{directive}A bad word.\n")),
            ("a.html", format!("{directive}<p>A bad word.</p>\n")),
        ] {
            let project = Project::new(&config, FLAG_BAD);
            project.write(file, &text);
            let run = project.json(&[file]);
            assert_eq!(run.code, Some(0), "{file}: {}{}", run.stdout, run.stderr);

            // The same directive over nothing is unused once the worker finishes.
            project.write(file, &text.replace("bad", "good"));
            assert_eq!(
                project.json(&[file]).rules(),
                ["omnicaliber/unused-suppression"],
                "{file}"
            );

            // Without a finished worker, nobody knows whether it is.
            project.worker("sys.exit(1)");
            let failed = project.json(&[file]);
            assert_eq!(failed.code, Some(2));
            assert!(failed.rules().is_empty(), "{file}: {}", failed.stdout);
        }
    }
}

const FLAG_SOURCE: &str = r"
text = r['source'].encode()
result = {'findings': [{'message': 'bad', 'location': {'kind': 'source',
    'span': {'start': i, 'end': i + 3}}}
    for i in range(len(text)) if text.startswith(b'bad', i)]}
";

#[test]
fn comment_spans_exclude_only_parsed_comments() {
    let project = Project::new(
        &json!({"rules": {"team/vendor": {}}}),
        r"
comments = r['comment_spans']
assert comments['supported'] == r['path'].endswith(('.py', '.tsx', '.ts'))
source = r['source'].encode()
spans = [c['span'] for c in comments['spans']]
for span in spans:
    assert source[span['start']:span['end']] in (b'// Vendor', b'/* Vendor */', b'# Vendor')
assert bool(comments['errors']) == (r['path'] == 'broken.ts')
result = {'findings': [
    {'message': 'vendor', 'location': {'kind': 'source', 'span': {'start': i, 'end': i+6}}}
    for i in range(len(source)) if source.startswith(b'Vendor', i)
    and not any(s['start'] <= i < s['end'] for s in spans)
]}
",
    );
    for (path, source) in [
        ("label.tsx", r#"const label = "Vendor"; // Vendor"#),
        ("jsx.tsx", "const label = <p>Vendor{/* Vendor */}</p>;"),
        (
            "template.ts",
            "const label = `😀 Vendor ${1 /* Vendor */}`;",
        ),
        ("string.ts", r#"const label = "// Vendor";"#),
        ("label.py", "label = '😀 # Vendor' # Vendor"),
        ("label.json", r#"{"label": "Vendor"}"#),
        ("label.yaml", "label: Vendor"),
        (
            "broken.ts",
            "const label = 'Vendor'; // Vendor\nconst x = ;",
        ),
    ] {
        project.write(path, source);
        let run = project.json(&[path]);
        assert_eq!(run.rules(), ["team/vendor"], "{path}: {}", run.stdout);
        assert_eq!(
            run.code,
            Some(if path == "broken.ts" { 2 } else { 1 }),
            "{}",
            run.stdout
        );
    }
}

#[test]
fn invalid_worker_response_preserves_comment_errors() {
    let project = Project::new(
        &json!({"rules": {"team/vendor": {}}}),
        "pathlib.Path('diagnostic').write_text(r['comment_spans']['errors'][0])\nresult = {}",
    );
    project.write("broken.ts", "// Vendor\nconst x = ;");
    let run = project.json(&["broken.ts"]);
    let expected = project.read("diagnostic");
    assert!(!expected.is_empty(), "{}", run.stdout);
    let report = run.report();
    let failures = report["artifacts"][0]["failures"].as_array().unwrap();
    assert!(
        failures.iter().any(|item| item["message"] == expected),
        "{report}"
    );
    assert!(
        failures
            .iter()
            .any(|item| item["message"].as_str().unwrap().contains("findings array")),
        "{report}"
    );
}

#[test]
fn configuration_comments_hide_source_worker_findings() {
    let project = Project::new(&json!({"rules": {"team/code": {}}}), FLAG_SOURCE);
    for (file, value) in [("a.yaml", "key: 'bad'"), ("a.toml", "key = 'bad'")] {
        project.write(file, value);
        assert_eq!(project.json(&[file]).rules(), ["team/code"]);
        for directive in [
            "omnicaliber-disable-next-line",
            "<!-- omnicaliber-disable-next-line -->",
        ] {
            project.write(file, &format!("# {directive}\n{value}\n"));
            let run = project.json(&[file]);
            assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        }
    }
}

#[test]
fn code_directives_apply_to_source_workers_prose_and_todos() {
    let config = json!({"rules": {
        "team/code": {}, "omnicaliber/no-em-dash": {},
        "omnicaliber/todo-date": {"options": {"today": "2026-12-10"}},
        "omnicaliber/unused-suppression": {},
    }});
    let project = Project::new(&config, FLAG_SOURCE);
    for (file, marker) in [("a.py", "#"), ("a.ts", "//")] {
        let target = format!("bad() {marker} TODO(2020-01-01): past—due");
        for (open, close) in [("", ""), ("<!-- ", " -->")] {
            let directive = |action: &str| {
                format!(
                    "{marker} {open}omnicaliber-{action} team/code omnicaliber/todo-date omnicaliber/no-em-dash: fixture{close}"
                )
            };
            let next = directive("disable-next-line");
            let start = directive("disable");
            let end = format!("{marker} omnicaliber-enable");
            let source = format!("{next}\n{target}\n{start}\npass_value = 1\n{target}\n{end}\n");
            project.write(file, &source);
            let run = project.run(&["--fix", file]);
            assert_eq!(run.code, Some(0), "{file}: {}{}", run.stdout, run.stderr);
            assert_eq!(project.read(file), source);
            project.write(file, &format!("{source}{target}\n"));
            let run = project.json(&[file]);
            assert_eq!(
                run.rules(),
                [
                    "team/code",
                    "omnicaliber/todo-date",
                    "omnicaliber/no-em-dash"
                ],
                "{}",
                run.stdout
            );
            project.write(
                file,
                &format!("bad() {marker} {open}omnicaliber-disable-line team/code: test{close}\n"),
            );
            assert_eq!(project.json(&[file]).rules(), [""; 0]);
        }
    }
}

#[test]
fn a_region_covers_later_comment_facts() {
    let config = json!({"rules": {"team/comments": {}, "omnicaliber/unused-suppression": {}}});
    let worker = format!(
        "{FIND_NOTHING}\
code = r['inputs']['code']
result['findings'] = [
    {{'message': 'bad word', 'facts': [{{'input': 'code', 'identity': code['identity'], 'fact': c['id']}}]}}
    for c in code['comments'] if 'bad' in c['text']
]"
    );
    let project = Project::new(&config, &worker);
    let directive = "# <!-- omnicaliber-disable team/comments -->";
    project.write(
        "a.py",
        &format!("{directive}\n# A bad word.\nx = 1\n\n# Also bad.\ny = 2\n"),
    );
    let run = project.json(&["a.py"]);
    assert_eq!(run.rules(), [""; 0], "{}", run.stderr);
    project.write("a.py", &format!("{directive}\n# A good word.\nx = 1\n"));
    assert_eq!(
        project.json(&["a.py"]).rules(),
        ["omnicaliber/unused-suppression"]
    );

    // A block comment's text starts on the line after its opening marker.
    let block = "/**\n * <!-- omnicaliber-disable team/comments -->\n * A bad word.\n */\n";
    for (file, code) in [("a.ts", "let x = 1;\n"), ("a.rs", "fn x() {}\n")] {
        project.write(file, &format!("{block}{code}"));
        let run = project.json(&[file]);
        assert_eq!(run.code, Some(0), "{file}: {}{}", run.stdout, run.stderr);
    }
}

#[test]
fn fixing_keeps_a_bare_directive_that_a_model_rule_might_use() {
    let config = json!({"rules": {"team/model": {}, "omnicaliber/unused-suppression": {}}});
    let project = Project::new(&config, "sys.exit(1)");
    let text = "<!-- omnicaliber-disable-next-line -->\nText.\n";
    project.write("a.md", text);
    project.write(
        "budget.json",
        r#"{"source": "test", "budget_usd": 0, "models": {}}"#,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(project.path())
        .env("OPENROUTER_API_KEY", "unused")
        .args(["--fix", "--budget", "budget.json", "a.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(project.read("a.md"), text, "{output:?}");
}

#[test]
fn every_unreadable_source_is_named_once() {
    let config = json!({
        "sources": {"terms": "missing.md"},
        "rules": {"team/terms": {}},
    });
    let project = Project::new(&config, FIND_NOTHING);
    project.write("a.md", "Text.\n");
    let run = project.run(&["a.md"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(
        run.stderr.matches("missing.md").count(),
        1,
        "{}",
        run.stderr
    );
}

#[test]
fn worker_rules_skip_files_they_cannot_check() {
    let config = json!({"rules": {"team/check": {}, "team/fields": {}}});
    let project = Project::new(&config, FIND_NOTHING);
    project.write("a.md", "Text.\n");
    project.write("b.json", r#"{"name": "x"}"#);
    let run = project.json(&["--verbose", "a.md", "b.json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("a.md: skipped team/fields")
            && run.stderr.contains("b.json: skipped team/check"),
        "{}",
        run.stderr
    );
    let named = project.run(&["--rule", "team/fields", "a.md"]);
    assert_eq!(named.code, Some(2));
    assert!(
        named.stderr.contains("team/fields can't check any input"),
        "{}",
        named.stderr
    );
}

#[test]
fn a_conceptual_type_gates_a_worker_before_it_starts() {
    let config = json!({
        "facets": {"genre": {"signals": [
            {"type": "genre/adr@1", "paths": ["adr/**"], "front_matter": ["decision"]},
            {"type": "genre/guide@1", "paths": ["guides/**"]},
        ]}},
        "rules": {"team/check": {"requires": "genre/adr@1"}},
    });
    let project = Project::new(&config, FLAG_BAD);
    for directory in ["adr", "guides"] {
        fs::create_dir(project.path().join(directory)).unwrap();
        project.write(&format!("{directory}/a.md"), "A bad word.\n");
    }
    project.write("typed.md", "---\ntype: decision\n---\n\nA bad word.\n");
    let run = project.json(&["--verbose", "guides/a.md"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(project.read("started"), "");
    assert!(
        run.stderr.contains("guides/a.md: skipped team/check"),
        "{}",
        run.stderr
    );
    let run = project.json(&["adr/a.md", "typed.md"]);
    assert_eq!(run.rules().len(), 2, "{}{}", run.stdout, run.stderr);
}

#[test]
fn the_configured_reporter_renders_unless_a_format_is_named() {
    let mut config = both_rules();
    config["reporter"] = json!({"id": "team/summary", "options": {}});
    let reporting = format!(
        "if r['operation'] == 'report':\n    result = {{'text': 'RENDERED ' + r['report']['gate'] + ' ' + r['report']['command']['outcome'] + '\\n'}}\nelse:\n{}",
        FLAG_BAD
            .trim()
            .lines()
            .fold(String::new(), |text, line| format!("{text}    {line}\n"))
    );
    let project = Project::new(&config, &reporting);
    project.write("a.md", "A bad word.\n");
    let run = project.run(&["a.md"]);
    assert_eq!(run.stderr, "");
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (Some(1), "RENDERED findings succeeded\n")
    );
    let text = project.run(&["--output-format", "text", "a.md"]);
    assert_eq!(text.code, Some(1));
    assert!(
        text.stdout.contains("a.md:1:3: error: team/check") || text.stdout.contains("bad word")
    );
    assert!(!text.stdout.contains("RENDERED"));

    project.worker(&reporting.replace(
        "result = {'text'",
        "sys.exit('no report')\n    result = {'text'",
    ));
    let failed = project.run(&["a.md"]);
    assert_eq!(failed.code, Some(2));
    assert!(failed.stdout.contains("bad word"), "{}", failed.stdout);
    assert!(
        failed.stderr.contains("reporter failed"),
        "{}",
        failed.stderr
    );
}

#[test]
fn model_workers_need_a_budget_and_a_plan_marks_their_cost_unknown() {
    let config = json!({"rules": {"team/model": {}, "team/check": {}}});
    let project = Project::new(&config, FLAG_BAD);
    project.write("a.md", "A bad word.\n");
    let refused = project.run(&["a.md"]);
    assert_eq!(refused.code, Some(2));
    assert!(
        refused
            .stderr
            .contains("team/model calls models, which needs --budget"),
        "{}",
        refused.stderr
    );
    assert_eq!(project.run(&["--rule", "team/check", "a.md"]).code, Some(1));

    fs::remove_file(project.path().join("started")).unwrap();
    project.write("budget.json5", r#"{"source": "test prices", "models": {"typesafe/jev-1.14": {"per_request": 0.001,
            "input_per_million": 0, "output_per_million": 0, "bytes_per_token": 4, "output_tokens": 100}}}"#);
    let body = format!(
        r"if r['operation'] == 'plan-inputs@1':
    open('started','a').write('plan\n')
    result = {{
        'request_identity': r['request_identity'],
        'requests': [{{'name':'titles','capability':'omnicaliber/headings@1','fields':{{}}}}]
    }}
else:
    {}",
        FLAG_BAD.replace('\n', "\n    ")
    );
    project.worker(&body);
    let args = ["--plan", "--budget", "budget.json5", "a.md"];
    let blocked = project.run(&[&["--sandbox-only"][..], &args].concat());
    assert_eq!(blocked.code, Some(2));
    assert!(
        blocked.stderr.contains("sandbox-only"),
        "{}",
        blocked.stderr
    );
    assert_eq!(project.read("started"), "");
    let plan = project.run(&args);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    let report = plan.report();
    assert_eq!(
        report["unpriced_worker_rules"],
        json!([{"rule": "team/model", "files": 1, "estimated_usd": null}])
    );
    assert_eq!(report["estimated_usd"], Value::Null);
    assert!(report["summary"]["estimated_requests"].is_null());
    assert_eq!(report["summary"]["partial"], true);
    assert!(report["summary"]["headroom_usd"].is_null());
    assert_eq!(project.read("started"), "check\nplan\n");
    project.worker("raise RuntimeError('cannot collect inputs')");
    let failed = project.run(&args);
    assert_eq!(failed.code, Some(2), "{}", failed.stderr);
    assert!(failed.stderr.contains("team/model"), "{}", failed.stderr);
}

#[test]
fn fix_passes_include_worker_and_built_in_rules() {
    let replace = FLAG_BAD.replace(
        "'span': span(i)}}",
        "'span': span(i)}, 'fix': {'safety': 'safe', 'edits': [{'span': span(i), 'replacement': 'good'}]}}",
    );
    let config = json!({"rules": {
        "team/check": {},
        "omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}},
    }});
    let project = Project::new(&config, &replace);
    project.write("a.md", "We utilize a bad word.\n");
    let preview = project.run(&["--fix-dry-run", "--unsafe-fixes", "a.md"]);
    assert!(
        preview.stdout.contains("+We use a good word."),
        "{}{}",
        preview.stdout,
        preview.stderr
    );
    assert_eq!(project.read("a.md"), "We utilize a bad word.\n");
    let fixed = project.run(&["--fix", "--unsafe-fixes", "a.md"]);
    assert_eq!(fixed.code, Some(0), "{}{}", fixed.stdout, fixed.stderr);
    assert_eq!(project.read("a.md"), "We use a good word.\n");
}

#[test]
fn files_that_need_the_whole_source_allowance_finish_beside_others() {
    let config = json!({
        "source_memory_mib": 2,
        "overrides": [{"files": ["mapped-*"], "rules": {"team/check": {"enabled": false}, "team/mapped": {}}}],
    });
    let project = Project::new(&config, FIND_NOTHING);
    let files: Vec<String> = (0..4)
        .flat_map(|n| [format!("mapped-{n}.txt"), format!("plain-{n}.md")])
        .collect();
    for file in &files {
        project.write(file, "Some text.\n");
    }
    let mut args = vec!["--jobs", "8"];
    args.extend(files.iter().map(String::as_str));
    let run = project.json(&args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for artifact in run.report()["artifacts"].as_array().unwrap() {
        let mapped = artifact["path"].as_str().unwrap().starts_with("mapped");
        let rule = if mapped { "team/mapped" } else { "team/check" };
        assert_eq!(artifact["completed"], json!([rule]), "{artifact}");
    }

    // A file over the limit fails its worker rules only.
    let mut config: Value = serde_json::from_str(&project.read("omnicaliber.json")).unwrap();
    config["rules"]["omnicaliber/no-em-dash"] = json!({});
    project.write("omnicaliber.json", &config.to_string());
    project.write(
        "big.md",
        &format!("One \u{2014} two. {}", "x ".repeat(1_100_000)),
    );
    let run = project.json(&["big.md"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(run.rules(), ["omnicaliber/no-em-dash"]);
    assert!(
        run.stderr.contains("source_memory_mib") || run.stderr.contains("memory"),
        "{}",
        run.stderr
    );
}

#[test]
fn text_output_names_the_source_that_holds_the_evidence() {
    let config = json!({"rules": {"team/terms": {}}, "sources": {"terms": "terms.md"}});
    let worker = format!(
        "{FIND_NOTHING}\
terms = r['inputs']['terms']
at = [{{'input': 'terms', 'identity': terms['identity'], 'fact': terms['headings'][-1]['id']}}]
result['findings'] = [{{'message': 'bad term', 'facts': at}}]"
    );
    let project = Project::new(&config, &worker);
    project.write("terms.md", "# One\n\n## Two\n");
    project.write("a.md", "# A\n");
    let run = project.run(&["a.md"]);
    assert!(
        run.stdout
            .contains("terms.md:3:1: error: team/terms: bad term"),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(!run.stdout.contains("a.md:3:1"), "{}", run.stdout);
}

#[test]
fn workers_read_stdin_and_named_formats() {
    use std::{io::Write, process::Stdio};
    let project = Project::new(&json!({}), FLAG_BAD);
    project.write("README", "A bad word.\n");
    let run = project.json(&["--format", "markdown", "README"]);
    assert_eq!(run.rules(), ["team/check"], "{}", run.stderr);
    // An unknown type fails its own file, as it does for the built-in rules.
    project.write("page.rst", "A bad word.\n");
    project.write("page.md", "A bad word.\n");
    let run = project.json(&["README", "page.rst", "page.md"]);
    assert_eq!(run.rules(), ["team/check"], "{}", run.stderr);
    for message in ["no file extension", "unknown file extension `.rst`"] {
        assert!(run.stderr.contains(message), "{}", run.stderr);
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(project.path())
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"A bad word.\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("bad word"));
}

#[test]
fn describe_reports_worker_rules_and_run_settings_without_starting_them() {
    let config = json!({
        "rules": {"team/check": {"severity": "warning"}, "team/model": {}, "omnicaliber/no-em-dash": {}},
        "formats": {"notes": {"id": "team/notes", "options": {}}},
        "sources": {"terms": "terms.md"},
        "reporter": {"id": "team/summary", "options": {}},
    });
    let project = Project::new(&config, "open('started', 'w')\nresult = {}");
    let run = project.invoke(&["describe", "a.md"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report = run.report();
    let rules = report["files"][0]["rules"].as_array().unwrap();
    let rule = |id: &str| rules.iter().find(|rule| rule["id"] == id).unwrap();
    let check = rule("team/check");
    assert_eq!(check["origin"], "rules");
    assert_eq!(check["plugin"], json!({"id": "team", "version": "1.0.0"}));
    assert_eq!(
        (&check["severity"], &check["blocks"]),
        (&json!("warning"), &json!(false))
    );
    for absent in ["analysis", "summary", "rationale", "fix", "unavailable"] {
        assert!(check.get(absent).is_none(), "{check}");
    }
    assert_eq!(rule("team/model")["services"], json!(["decision-model"]));
    assert_eq!(check["locality"], "project");
    assert_eq!(rule("omnicaliber/no-em-dash")["locality"], "occurrence");
    assert!(rule("omnicaliber/no-em-dash")["summary"].is_string());
    let settings = &report["settings"];
    assert_eq!(settings["formats"]["notes"]["id"], "team/notes");
    assert_eq!(settings["reporter"]["id"], "team/summary");
    assert_eq!(settings["sources"]["terms"], "terms.md");
    assert_eq!(settings["plugins"][0]["manifest"]["id"], "team");

    for (format, expected) in [
        (
            "text",
            "team/check: warning (advisory), can depend on other files, plugin team 1.0.0",
        ),
        (
            "markdown",
            "- **`team/check`** (warning, advisory). Supplied by plugin team 1.0.0.",
        ),
    ] {
        let run = project.invoke(&["describe", "--output-format", format, "a.md"]);
        assert!(run.stdout.contains(expected), "{}", run.stdout);
    }
    let guidance = project.invoke(&["describe", "--output-format", "guidance", "a.md"]);
    assert_eq!(guidance.code, Some(0), "{}", guidance.stderr);
    assert!(
        guidance
            .stdout
            .contains("**Advice** `team/check`. No writing guidance available."),
        "{}",
        guidance.stdout
    );
    let explained = project.invoke(&["rule", "explain", "team/check"]);
    assert_eq!(explained.code, Some(2));
    assert!(
        explained.stderr.contains("omnicaliber describe"),
        "{}",
        explained.stderr
    );
    assert_eq!(project.read("started"), "");
}

#[test]
fn a_worker_program_that_cannot_start_is_reported_once() {
    for (program, expected) in [
        ("./missing.py", "cannot start team"),
        ("no-such-program-here", "not found on PATH"),
    ] {
        let project = Project::new(&both_rules(), FIND_NOTHING);
        let manifest = project.read("plugin.json").replace("python3", program);
        project.write("plugin.json", &manifest);
        project.write("a.md", "One \u{2014} two.\n");
        let run = project.json(&["a.md"]);
        assert_eq!(run.code, Some(2));
        assert_eq!(run.rules(), ["omnicaliber/no-em-dash"]);
        let lines: Vec<_> = run
            .stderr
            .lines()
            .filter(|line| line.contains("team/check"))
            .collect();
        assert_eq!(lines.len(), 1, "{}", run.stderr);
        assert!(lines[0].contains(expected), "{}", run.stderr);
    }
}

/// Markdown reports an invalid directive whatever rules run, and so does code.
#[test]
fn invalid_directives_in_code_fail_a_run_with_only_worker_rules() {
    let types = json!({"genre": {"signals": [{"type": "genre/test@1", "paths": ["test.py"]}]}});
    for rules in [
        json!({"team/comments": {}}),
        json!({"team/comments": {}, "omnicaliber/no-em-dash": {}}),
        // The file's type leaves only the worker rule.
        json!({"team/comments": {}, "omnicaliber/no-em-dash": {"requires": "genre/test@1"}}),
    ] {
        let config = json!({"rules": rules, "facets": types});
        let project = Project::new(&config, FIND_NOTHING);
        project.write("a.py", "# <!-- omnicaliber-disable BadId -->\nx = 1\n");
        let run = project.run(&["a.py"]);
        assert_eq!(run.code, Some(2), "{rules}: {}", run.stderr);
        assert_eq!(
            run.stderr.matches("invalid suppression directive").count(),
            1,
            "{rules}: {}",
            run.stderr
        );
    }
}

#[test]
fn a_directive_can_name_only_rules_that_a_plugin_defines() {
    let source =
        "<!-- omnicaliber-disable team/fields -->\n<!-- omnicaliber-disable team/typo -->\n";
    let code =
        "# <!-- omnicaliber-disable team/fields -->\n# <!-- omnicaliber-disable team/typo -->\n";
    for rules in [
        // Only `team/fields` is unselected, so it is known but doesn't run.
        json!({"team/check": {}, "team/comments": {}}),
        json!({"team/check": {}, "team/comments": {}, "omnicaliber/no-em-dash": {}, "omnicaliber/sync": {}}),
    ] {
        let project = Project::new(&json!({"rules": rules}), FIND_NOTHING);
        for (path, text) in [("a.md", source), ("a.html", source), ("a.py", code)] {
            project.write(path, text);
            let run = project.run(&[path]);
            assert_eq!(run.code, Some(2), "{path} {rules}: {}", run.stderr);
            let lines: Vec<_> = run
                .stderr
                .lines()
                .filter(|line| line.contains("suppressions:"))
                .collect();
            assert_eq!(lines.len(), 1, "{path} {rules}: {}", run.stderr);
            assert!(lines[0].starts_with(&format!("{path}:2:")), "{}", lines[0]);
            assert!(lines[0].contains("\"team/typo\""), "{}", lines[0]);
        }
    }
}

/// Code, YAML, and TOML comments are read one line at a time.
#[test]
fn a_line_of_a_longer_comment_is_not_a_lone_directive() {
    let rules = json!({"rules": {"omnicaliber/todo-date": {}}});
    let project = Project::new(&rules, FIND_NOTHING);
    for (path, marker) in [("a.rs", "//"), ("a.py", "#"), ("a.yaml", "#")] {
        for (lines, code) in [
            (
                [
                    "The host is built from",
                    "omnicaliber-example",
                    "and its tests.",
                ],
                0,
            ),
            (["", "omnicaliber-ignore", ""], 2),
        ] {
            let text = lines.map(|line| format!("{marker} {line}\n")).concat();
            project.write(path, &text);
            let run = project.run(&[path]);
            assert_eq!(run.code, Some(code), "{path} {lines:?}: {}", run.stderr);
        }
    }
}

#[test]
fn stages_that_read_the_same_comment_report_its_mistake_once() {
    let rules = json!({"rules": {
        "team/check": {}, "omnicaliber/no-em-dash": {}, "omnicaliber/sync": {},
        "omnicaliber/max-lines": {"options": {"max": 1}},
    }});
    let project = Project::new(&rules, FIND_NOTHING);
    project.write(
        "a.py",
        "# omnicaliber-enabel\nx = 1\n# <!-- omnicaliber-disabel -->\n",
    );
    let report = project.json(&["a.py"]).report();
    let artifact = &report["artifacts"][0];
    let lines: Vec<_> = artifact["failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|failure| failure["location"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [1, 3], "{}", artifact["failures"]);
    assert_eq!(artifact["execution_errors"].as_array().unwrap().len(), 2);
}

fn typed_rules() -> Value {
    json!({
        "facets": {"genre": {
            "question": "What kind of document is this?",
            "signals": [
                {"type": "genre/email@1", "paths": ["mail/**"], "front_matter": ["email"]},
                {"type": "genre/guide@1", "filenames": ["guide.md"]},
            ],
        }},
        "rules": {
            "team/check": {"requires": "genre/email@1"},
            "omnicaliber/no-em-dash": {"requires": "genre/email@1"},
        },
    })
}

#[test]
fn a_conceptual_type_gates_built_in_and_worker_rules_alike() {
    let project = Project::new(&typed_rules(), FLAG_BAD);
    fs::create_dir(project.path().join("mail")).unwrap();
    let text = "A bad word \u{2014} here.\n";
    project.write("mail/a.md", text);
    project.write("typed.md", &format!("---\ntype: email\n---\n\n{text}"));
    project.write("guide.md", text);
    // Signals decide every type, so the run needs no credential.
    let run = project.json(&["mail/a.md", "typed.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.rules().len(), 4, "{}", run.stdout);

    let discovered = project.run(&["guide*.md"]);
    assert!(discovered.stderr.is_empty(), "{}", discovered.stderr);
    let run = project.json(&["--verbose", "guide.md"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    for rule in ["team/check", "omnicaliber/no-em-dash"] {
        let line = format!("guide.md: skipped {rule}: applies only to files of type genre/email@1");
        assert!(run.stderr.contains(&line), "{}", run.stderr);
    }
}

#[test]
fn an_undecided_type_fails_only_the_rules_that_need_it() {
    let mut config = typed_rules();
    config["rules"]["omnicaliber/no-em-dash"] = json!({});
    let project = Project::new(&config, FLAG_BAD);
    project.write("a.md", "A bad word \u{2014} here.\n");
    let run = project.json(&["--no-env-file", "a.md"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(run.rules(), ["omnicaliber/no-em-dash"]);
    assert_eq!(project.read("started"), "");
    assert!(
        run.stderr
            .contains("a.md: team/check: conceptual type 'genre'")
            && run.stderr.contains("OPENROUTER_API_KEY"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_rule_with_an_undecided_type_does_not_stop_other_fixes() {
    let mut config = typed_rules();
    config["rules"] = json!({
        "team/check": {"requires": "genre/email@1"},
        "omnicaliber/no-em-dash": {},
        "omnicaliber/unused-suppression": {},
    });
    let project = Project::new(&config, FLAG_BAD);
    let dead = "<!-- omnicaliber-disable omnicaliber/no-em-dash -->";
    // The undecided rule might use a bare directive, so that one stays.
    let bare = "<!-- omnicaliber-disable -->";
    project.write("a.md", &format!("{dead}\n{bare}\n\nPlain text.\n"));
    let run = project.run(&["--no-env-file", "--fix", "a.md"]);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert_eq!(project.read("a.md"), format!("{bare}\n\nPlain text.\n"));
    assert!(
        run.stderr.contains("a.md: team/check: conceptual type"),
        "{}",
        run.stderr
    );
}

#[tokio::test]
async fn malformed_front_matter_fails_even_when_the_path_decides_the_type() {
    let mut config = typed_rules();
    config["facets"]["genre"]["question"] = json!("");
    let project = Project::new(&config, FLAG_BAD);
    fs::create_dir(project.path().join("mail")).unwrap();
    let text = "---\ntype: email\nfoo: [a\n---\n\nA bad word \u{2014} here.\n";
    let malformed = ["a.md", "mail/a.md"];
    for path in malformed {
        project.write(path, text);
    }
    project.write("mail/valid.md", "A bad word — here.");
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(project.path())
            .kill_on_drop(true)
            .args(["check", "--no-env-file", "--output-format", "json"])
            .args(malformed)
            .arg("mail/valid.md")
            .output(),
    )
    .await
    .expect("frontmatter check timed out")
    .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), malformed.len(), "{stderr}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let artifacts = report["artifacts"].as_array().unwrap();
    let file = |path: &str| artifacts.iter().find(|a| a["path"] == path).unwrap();
    for path in malformed {
        let prefix = format!("{path}: input: invalid front matter at line 4, column 1: ");
        assert!(
            stderr.lines().any(|line| line.starts_with(&prefix)),
            "{stderr}"
        );
        let artifact = file(path);
        assert_eq!(
            artifact["failures"].as_array().unwrap().len(),
            1,
            "{report}"
        );
        assert_eq!(artifact["failures"][0]["extension"], "input", "{report}");
        assert_eq!(artifact["findings"], json!([]), "{report}");
        assert_eq!(artifact["completed"], json!([]), "{report}");
    }
    let rules = json!(["omnicaliber/no-em-dash", "team/check"]);
    assert_eq!(file("a.md")["selected"], json!([]), "{report}");
    assert_eq!(file("mail/a.md")["selected"], rules, "{report}");
    let valid = file("mail/valid.md");
    assert_eq!(valid["completed"], rules, "{report}");
    let mut findings: Vec<_> = valid["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["rule_id"].as_str().unwrap())
        .collect();
    findings.sort_unstable();
    assert_eq!(
        findings,
        ["omnicaliber/no-em-dash", "team/check"],
        "{report}"
    );
}

#[test]
fn a_rule_skipped_for_its_type_is_not_complete() {
    let mut config = typed_rules();
    config["rules"] = json!({"omnicaliber/no-em-dash": {"requires": "genre/email@1"}});
    config["facets"]["genre"]["question"] = json!("");
    let project = Project::new(&config, FIND_NOTHING);
    for file in ["a.docx", "a.md"] {
        project.write(file, "PK");
        let run = project.json(&[file]);
        let report: Value = serde_json::from_str(&run.stdout).unwrap();
        let artifact = &report["artifacts"][0];
        assert_eq!(artifact["completed"], json!([]), "{file}: {artifact}");
        assert_eq!(artifact["skipped"][0]["rule"], "omnicaliber/no-em-dash");
    }
}

/// The configuration and the file can reach one directory by different routes.
#[cfg(unix)]
#[test]
fn path_settings_apply_through_a_symlink_to_the_project() {
    let outside = tempfile::tempdir().unwrap();
    let config = json!({
        "rules": {"omnicaliber/no-em-dash": {}},
        "exclude": ["vendor"],
        "overrides": [{
            "files": ["docs/**"],
            "rules": {"omnicaliber/no-em-dash": {"enabled": false}},
        }],
    });
    let project = Project::new(&config, FIND_NOTHING);
    for directory in ["docs", "vendor"] {
        fs::create_dir(project.path().join(directory)).unwrap();
        project.write(&format!("{directory}/a.md"), "One \u{2014} two.\n");
    }
    project.write("a.md", "One \u{2014} two.\n");
    // A link is matched where it stands, not where it points.
    std::os::unix::fs::symlink("docs/a.md", project.path().join("linked.md")).unwrap();
    // So is a linked directory.
    let shared = outside.path().join("shared");
    fs::create_dir(&shared).unwrap();
    fs::write(shared.join("a.md"), "One \u{2014} two.\n").unwrap();
    std::os::unix::fs::symlink(&shared, project.path().join("docs/shared")).unwrap();
    let link = outside.path().join("link");
    std::os::unix::fs::symlink(project.path(), &link).unwrap();
    for (from, files) in [
        (project.path(), link.as_path()),
        (link.as_path(), project.path()),
        (link.as_path(), link.as_path()),
    ] {
        let run = |file: &str| {
            let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .arg("check")
                .current_dir(outside.path())
                .arg("--config")
                .arg(from.join("omnicaliber.json"))
                .arg("--force-exclude")
                .arg(files.join(file))
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()
        };
        assert_eq!(run("docs/a.md"), "", "{from:?}");
        assert_eq!(run("docs/shared/a.md"), "", "{from:?}");
        assert_eq!(run("vendor/a.md"), "", "{from:?}");
        assert!(run("a.md").contains("no-em-dash"), "{from:?}");
        assert!(run("linked.md").contains("no-em-dash"), "{from:?}");
    }
}

/// Wait for a process to disappear; init reaps an orphan some time after it dies.
#[cfg(unix)]
fn gone(pid: &str) -> bool {
    (0..200).any(|_| {
        let alive = Command::new("/bin/kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        if alive {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        !alive
    })
}

#[cfg(unix)]
#[test]
fn a_signal_stops_what_a_worker_started() {
    use std::time::{Duration, Instant};
    for (signal, repeated, expected) in [
        ("-INT", false, 2),
        ("-INT", true, 2),
        ("-TERM", false, 128 + 15),
        ("-QUIT", false, 128 + 3),
    ] {
        let project = Project::new(
            &json!({}),
            "import os, subprocess, time\n\
             child = subprocess.Popen(['sleep', '300'])\n\
             pathlib.Path('pid.tmp').write_text(str(child.pid))\n\
             os.rename('pid.tmp', 'pid')\n\
             time.sleep(300)",
        );
        project.write("a.md", "Text.\n");
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(project.path())
            .arg("a.md")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("{signal}: still running after a minute");
            }
            if !project.read("pid").is_empty() {
                for _ in 0..=usize::from(repeated) {
                    Command::new("/bin/kill")
                        .args([signal, &child.id().to_string()])
                        .stderr(std::process::Stdio::null())
                        .status()
                        .unwrap();
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(child.wait().unwrap().code(), Some(expected), "{signal}");
        let descendant = project.read("pid");
        assert!(gone(&descendant), "{signal}: {descendant} is still alive");
    }
}

#[test]
fn protected_worker_keeps_findings_and_honors_path_exceptions() {
    let project = Project::new(
        &json!({
            "rules": {"team/check": {"allow_inline_suppression": false}},
            "overrides": [{"files": ["b.md"], "rules": {"team/check": {"allow_inline_suppression": true}}}]
        }),
        FLAG_BAD,
    );
    for file in ["a.md", "b.md"] {
        project.write(file, "<!-- omnicaliber-disable: fixture -->\nA bad word.\n");
    }
    let run = project.json(&["a.md", "b.md"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(
        run.rules(),
        ["omnicaliber/forbidden-suppression", "team/check"]
    );
}

#[tokio::test]
async fn fix_removes_a_directive_prohibited_by_both_source_and_worker_rules() {
    let project = Project::new(
        &json!({"rules": {
            "team/check": {"allow_inline_suppression": false},
            "omnicaliber/max-lines": {"allow_inline_suppression": false, "options": {"max": 1}}
        }}),
        FLAG_BAD,
    );
    project.write(
        "a.md",
        "<!-- omnicaliber-disable omnicaliber/max-lines team/check: fixture -->\nText.\n",
    );
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command.arg("check");
    command
        .current_dir(project.path())
        .args(["--fix", "a.md"])
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(project.read("a.md"), "Text.\n");
}

#[tokio::test]
async fn describe_worker_guidance_uses_only_typed_options_offline() {
    let project = Project::new(
        &json!({
            "rules": {"team/check": {"options": {"max": 9, "strict": false, "{max": 9}}},
            "overrides": [
                {"files": ["short.md"], "rules": {"team/check": {"options": {"max": 4, "strict": true}}}},
                {"files": ["unsafe.md"], "rules": {"team/check": {"options": {"max": "SECRET\n# heading", "strict": true}}}}
            ]
        }),
        FLAG_BAD,
    );
    let mut manifest: Value = serde_json::from_str(&project.read("plugin.json")).unwrap();
    let rule = &mut manifest["rules"]["check"];
    rule["options_schema"] = json!({"type":"object"});
    rule["guidance"] = json!("Use at most {number:max} words. Strict mode {bool:strict}.");
    project.write("plugin.json", &manifest.to_string());
    let generate = async || {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(project.path())
            .kill_on_drop(true)
            .args([
                "describe",
                "--output-format",
                "guidance",
                "new.md",
                "short.md",
                "unsafe.md",
            ]);
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .unwrap()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let output = generate().await;
    assert_eq!(output, generate().await);
    assert!(
        output.contains("Use at most 9 words. Strict mode false."),
        "{output}"
    );
    assert!(output.contains("Use at most 4 words. Strict mode true."));
    assert!(output.contains("No writing guidance available."));
    assert!(!output.contains("SECRET") && !output.contains("worker.py"));
    for invalid in [
        "![example](https://example.org/pixel)",
        "Use {number:{max} words.",
    ] {
        manifest["rules"]["check"]["guidance"] = json!(invalid);
        project.write("plugin.json", &manifest.to_string());
        let rejected = generate().await;
        assert!(rejected.contains("### All matched files\n\n- **Required** `team/check`. No writing guidance available."), "{rejected}");
        assert!(!rejected.contains("pixel") && !rejected.contains("Use 9 words."));
    }
    assert!(!project.path().join("started").exists());
}

#[tokio::test]
async fn check_guidance_uses_effective_rules_without_starting_workers() {
    let project = Project::new(
        &json!({
            "rules": {
                "team/check": {"severity": "warning", "options": {"max": 9}},
                "team/code": {"enabled": false},
                "omnicaliber/html-description-required": {}
            },
            "overrides": [
                {"files": ["short.md"], "rules": {"team/check": {"options": {}}}},
                {"files": ["skip.md"], "rules": {"team/check": {"enabled": false}, "omnicaliber/no-em-dash": {}}}
            ]
        }),
        FLAG_BAD,
    );
    let mut manifest: Value = serde_json::from_str(&project.read("plugin.json")).unwrap();
    manifest["rules"]["check"]["options_schema"] = json!({"type": "object"});
    project.write("plugin.json", &manifest.to_string());
    let check = async |args: &[&str], code: i32| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(project.path())
            .kill_on_drop(true)
            .args(["describe", "--check-guidance"])
            .args(args);
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        String::from_utf8(result.stderr).unwrap()
    };
    let missing = check(&[], 1).await;
    assert!(
        missing.contains("repository default: team/check: manifest has no guidance"),
        "{missing}"
    );
    assert!(!missing.contains("team/code"));
    check(&["--rule", "omnicaliber/html-description-required"], 0).await;
    check(&["skip.md"], 0).await;
    check(&["--rule", "team/code"], 2).await;
    check(&["--output-format", "guidance"], 2).await;
    manifest["rules"]["check"]["guidance"] = json!("Use at most {number:max} words.");
    project.write("plugin.json", &manifest.to_string());
    check(&[], 0).await;
    let unresolved = check(&["new.md", "short.md"], 1).await;
    assert!(
        unresolved.contains("short.md: team/check: guidance template"),
        "{unresolved}"
    );
    assert!(!unresolved.contains("new.md: team/check"));
    let partial = check(&["missing-dir/*.md", "short.md"], 2).await;
    assert!(partial.contains("missing-dir"), "{partial}");
    assert!(
        partial.contains("short.md: team/check: guidance template"),
        "{partial}"
    );
    assert!(!project.path().join("started").exists());
}

impl Project {
    async fn policy(&self, cases: Value, status: i32) -> String {
        self.policy_with_args(cases, status, &[]).await
    }

    async fn policy_with_args(&self, cases: Value, status: i32, args: &[&str]) -> String {
        self.policy_suite(json!({"cases":cases}), status, args)
            .await
    }

    async fn policy_suite(&self, mut suite: Value, status: i32, args: &[&str]) -> String {
        fs::create_dir_all(self.path().join("tests")).unwrap();
        suite["config"] = json!("../omnicaliber.json");
        self.write("tests/suite.json", &suite.to_string());
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(self.path())
                .args(["test", "tests/suite.json"])
                .args(args)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("project test timed out")
        .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    }
}

fn counted_policy() -> Project {
    let project = Project::new(
        &json!({
            "rules":{"team/check":{"severity":"warning"},"omnicaliber/no-em-dash":{}},
            "overrides":[{"files":["strict.md"],"rules":{"team/check":{"severity":"error"}}}]
        }),
        &format!(
            "{FLAG_BAD}
result['targets_examined'] = 1
if 'broken' in text:
    result['errors'] = ['bad-header']
if 'edit' in text:
    open(__file__, 'a').write('\\n# changed implementation\\n')
"
        ),
    );
    let worker = format!(
        "open('events','a').write('start\\n')\n{}\nopen('events','a').write('closed\\n')\n",
        project.read("worker.py")
    );
    project.write("worker.py", &worker);
    project
}

#[tokio::test]
async fn project_policy_reuses_only_named_workers_across_independent_cases() {
    let project = counted_policy();
    let mut cases = json!([
        {"name":"warning","path":"a.md","text":"bad — idea","expect":[
            {"rule":"team/check","findings":[{"line":1,"severity":"warning"}]},
            {"rule":"omnicaliber/no-em-dash","lines":[1]}]},
        {"name":"override","path":"strict.md","text":"bad","expect":[
            {"rule":"team/check","findings":[{"line":1,"severity":"error"}]}]},
        {"name":"clean","path":"a.md","text":"good","expect":[
            {"rule":"team/check","lines":[]},{"rule":"omnicaliber/no-em-dash","lines":[]}]}
    ]);
    for _ in 0..2 {
        project.write("events", "");
        let isolated = project.policy(cases.clone(), 0).await;
        assert_eq!(project.read("events"), "start\nclosed\n".repeat(3));
        project.write("events", "");
        let shared = project
            .policy_suite(json!({"cases":cases,"reuse_workers":["team"]}), 0, &[])
            .await;
        assert_eq!(shared, isolated);
        assert_eq!(project.read("events"), "start\nclosed\n");
        cases.as_array_mut().unwrap().reverse();
    }
    let mut config: Value = serde_json::from_str(&project.read("omnicaliber.json")).unwrap();
    config["plugins"].as_array_mut().unwrap().push(json!({
        "manifest": Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/plugins/phrases.json"),
        "version":"1.0.0"
    }));
    project.write("omnicaliber.json", &config.to_string());
    project.write("events", "");
    project
        .policy_suite(json!({"cases":cases,"reuse_workers":["phrases"]}), 0, &[])
        .await;
    assert_eq!(project.read("events"), "start\nclosed\n".repeat(3));
}

#[tokio::test]
async fn project_policy_retires_workers_before_recovery() {
    let project = counted_policy();
    let good = json!({"name":"next","path":"a.md","text":"good","expect":[{"rule":"team/check","lines":[]}]});
    for (text, status) in [
        ("bad", 1),
        ("broken", 2),
        ("edit", 2),
        ("expected broken", 0),
    ] {
        let mut first = good.clone();
        first["name"] = json!("first");
        first["text"] = json!(text);
        if text == "expected broken" {
            first["expect"] = json!([]);
            first["stop"] =
                json!({"rule":"team/check","status":"failed","reason_contains":"bad-header"});
        }
        let cases = json!([first, good]);
        let isolated = project.policy(cases.clone(), status).await;
        project.write("events", "");
        let shared = project
            .policy_suite(json!({"cases":cases,"reuse_workers":["team"]}), status, &[])
            .await;
        assert_eq!(shared, isolated);
        assert!(!shared.contains("FAIL next"), "{shared}");
        assert_eq!(
            project.read("events"),
            "start\nclosed\n".repeat(2),
            "{text}"
        );
    }
}

#[tokio::test]
async fn project_policy_rejects_non_process_ids_before_running_cases() {
    let project = counted_policy();
    project.write(
        "browser.json",
        &json!({"protocol":2,"id":"browser","version":"1.0.0",
        "browser_module":"scanner.mjs","rules":{"scan":{"requires":["omnicaliber/live-page@1"],
        "options_schema":{"type":"object"}}}})
        .to_string(),
    );
    project.write("scanner.mjs", "");
    let mut config: Value = serde_json::from_str(&project.read("omnicaliber.json")).unwrap();
    config["plugins"]
        .as_array_mut()
        .unwrap()
        .push(json!({"manifest":"browser.json","version":"1.0.0"}));
    project.write("omnicaliber.json", &config.to_string());
    for id in ["missing", "team/check", "browser"] {
        let error = project.policy_suite(json!({"reuse_workers":[id],"cases":[
            {"name":"skip","path":"a.md","text":"bad","expect":[{"rule":"team/check","lines":[1]}]}
        ]}), 2, &[]).await;
        assert!(
            error.contains(id) && error.contains("configured process plugin"),
            "{error}"
        );
    }
    assert_eq!(project.read("events"), "");
}

#[tokio::test]
async fn project_policy_runs_every_rule_on_the_virtual_article() {
    let dash = "omnicaliber/no-em-dash";
    let project = Project::new(
        &json!({
            "rules":{"team/check":{}, "omnicaliber/front-matter-truncated-value":{}},
            "overrides":[{"files":["content/articles/*.md"],"rules":{(dash):{"enabled":true}},
                "structured":{"front_matter_fields":["Title"]}}]
        }),
        FLAG_BAD,
    );
    let path = "content/articles/example.md";
    fs::create_dir_all(project.path().join("content/articles")).unwrap();
    project.write(path, "On disk.");
    let title = "---\nTitle: Hello — world\nSlug: hello-world\n---\n\nSome text.";
    let cases = json!([
        {"name":"title", "path":path, "text":title, "expect":[{"rule":dash,"lines":[2]}]},
        {"name":"comma", "path":path, "text":title.replace(" —", ","), "expect":[{"rule":dash,"lines":[]}]},
        {"name":"both", "path":"content/articles/new.md", "text":"bad — word",
         "expect":[{"rule":dash,"lines":[1]}, {"rule":"team/check","lines":[1]}]},
        {"name":"ignore other findings", "path":path, "text":"bad", "expect":[{"rule":dash,"lines":[]}]}
    ]);
    project.policy(cases.clone(), 0).await;
    assert_eq!(project.read("started").lines().count(), 4);
    assert_eq!(project.read(path), "On disk.");
    assert!(!project.path().join("content/articles/new.md").exists());
    let mut wrong = cases;
    wrong[0]["expect"][0]["lines"] = json!([3]);
    let errors = project.policy(wrong, 1).await;
    assert!(
        errors.contains("title (content/articles/example.md)")
            && errors.contains("expected lines [3], actual [2]"),
        "{errors}"
    );
}

#[tokio::test]
async fn project_policy_focus_keeps_path_settings_and_skips_unrelated_workers() {
    let dash = "omnicaliber/no-em-dash";
    let project = Project::new(
        &json!({
            "rules":{"team/check":{}, (dash):{"enabled":false}},
            "overrides":[{"files":["*.md"],"exclude":["off.md"],"rules":{(dash):{"enabled":true,"severity":"error"}}}]
        }),
        FLAG_BAD,
    );
    let cases = json!([
        {"name":"dash","path":"a.md","text":"bad — word","rules":[dash],
         "expect":[{"rule":dash,"findings":[{"line":1,"severity":"error"}]}]},
        {"name":"off","path":"off.md","text":"bad — word","rules":[dash],
         "expect":[{"rule":dash,"disabled":true}]},
        {"name":"absent","path":"a.md","text":"bad","rules":["omnicaliber/required-sections"],
         "expect":[{"rule":"omnicaliber/required-sections","out_of_scope":true}]}
    ]);
    let detail = project
        .policy_with_args(cases.clone(), 0, &["--verbose"])
        .await;
    assert!(
        detail.contains("completed: omnicaliber/no-em-dash") && detail.contains("completed: none"),
        "{detail}"
    );
    assert_eq!(project.read("started"), "");
    let mut invalid = cases[0].clone();
    for rules in [
        json!([]),
        json!(null),
        json!([""]),
        json!([dash, dash]),
        json!(["team/check"]),
        json!([dash, "team/typo"]),
    ] {
        invalid["rules"] = rules;
        assert!(project.policy(json!([invalid]), 2).await.contains("rule"));
    }
    invalid["rules"] = json!([dash]);
    invalid["stop"] = json!({"rule":"team/check","status":"failed","reason_contains":"oops"});
    assert!(
        project
            .policy(json!([invalid]), 2)
            .await
            .contains("outside rules")
    );
    assert_eq!(project.read("started"), "");
    let mut both = cases[0].clone();
    both["rules"] = json!([dash, "team/check"]);
    project.policy(json!([both]), 0).await;
    assert_eq!(project.read("started").lines().count(), 1);
}

#[tokio::test]
async fn project_policy_verbose_includes_type_skips_without_an_assertion() {
    let mut config = typed_rules();
    let dash = "omnicaliber/no-em-dash";
    config["rules"][dash] = json!({});
    let project = Project::new(&config, FLAG_BAD);
    let cases = json!([{"name":"guide","path":"guide.md","text":"bad — word",
        "rules":[dash,"team/check"],"expect":[{"rule":dash,"lines":[1]}]}]);
    let detail = project.policy_with_args(cases, 0, &["--verbose"]).await;
    assert!(
        detail.contains("skipped team/check: applies only to files of type genre/email@1"),
        "{detail}"
    );
    assert_eq!(project.read("started"), "");
}

#[tokio::test]
async fn project_policy_requires_evidence_for_clean_results() {
    let project = Project::new(
        &json!({
            "rules":{"team/check":{}, "omnicaliber/no-em-dash":{}},
            "overrides":[{"files":["empty.json"], "rules":{}, "structured":{"records":"$[*]","fields":["$.title"]}},
                         {"files":["off.md"], "rules":{"omnicaliber/no-em-dash":{"enabled":false}}}]
        }),
        FIND_NOTHING,
    );
    let clean = |path: &str, text: &str, rule: &str| json!({"name":path,"path":path,"text":text,"expect":[{"rule":rule,"lines":[]}]});
    let dash = "omnicaliber/no-em-dash";
    let errors = project
        .policy(
            json!([
                clean("off.md", "Hello", dash),
                clean("blank.md", "  ", dash),
                clean("skip.json", "[]", dash),
                clean("empty.json", "[]", dash),
                clean("unknown.md", "Hello", "team/check")
            ]),
            1,
        )
        .await;
    for path in [
        "off.md",
        "blank.md",
        "skip.json",
        "empty.json",
        "unknown.md",
    ] {
        assert!(errors.contains(&format!("FAIL {path} ")), "{errors}");
    }
    assert!(
        errors.contains("structured prose rules require explicit fields selectors"),
        "{errors}"
    );
    let worker = json!([clean("worker.md", "Hello", "team/check")]);
    project.worker("result = {'findings': [], 'targets_examined': 0}");
    assert!(
        project
            .policy(worker.clone(), 1)
            .await
            .contains("targets_examined")
    );
    project.worker("result = {'findings': [], 'targets_examined': 1}");
    project.policy(worker, 0).await;
    project.worker("result = {'findings': [], 'errors': ['cannot read input']}");
    let errors = project
        .policy(json!([clean("failed.md", "Hello", dash)]), 2)
        .await;
    assert!(
        errors.contains("failed.md") && errors.contains("cannot read input"),
        "{errors}"
    );
}

#[tokio::test]
async fn project_policy_rejects_vacuous_suites_and_parent_paths() {
    let project = Project::new(&both_rules(), FLAG_BAD);
    project.policy(json!([]), 2).await;
    project
        .policy(
            json!([{"name":"empty","path":"a.md","text":"test","expect":[]}]),
            2,
        )
        .await;
    project.policy(json!([{"name":"outside","path":"../a.md","text":"test","expect":[{"rule":"team/check","lines":[]}]}]),2).await;
    assert_eq!(project.read("started"), "");
}

#[tokio::test]
async fn project_policy_compares_a_new_fixture_with_existing_files() {
    let project = Project::new(&both_rules(), FLAG_BAD);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/file-sets");
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(example.join("project.json")).unwrap()).unwrap();
    manifest["command"][1] = json!(example.join("rules.py").canonicalize().unwrap());
    project.write("project.json", &manifest.to_string());
    let rule = "project/one-action-version";
    project.write(
        "omnicaliber.json",
        &json!({
            "plugins":[{"manifest":"project.json","version":"1.0.0"}],
            "rules":{(rule):{"sets":{"workflows":{"files":["*.yml"]}}}}
        })
        .to_string(),
    );
    project.write("a.yml", "jobs: {build: {uses: checkout@v5}}");
    project
        .policy(
            json!([{
                "name":"new workflow", "path":"b.yml", "rules":[rule], "text":"jobs: {build: {uses: checkout@v4}}",
                "expect":[{"rule":rule, "lines":[1]}]
            }]),
            0,
        )
        .await;
    assert!(!project.path().join("b.yml").exists());

    let dash = "omnicaliber/no-em-dash";
    fs::create_dir(project.path().join("other")).unwrap();
    project.write("other/b.md", "on disk");
    project.write(
        "omnicaliber.json",
        &json!({
            "plugins":[{"manifest":"project.json","version":"1.0.0"}],
            "rules":{(rule):{"sets":{"workflows":{"files":["other/*.md"]}}}, (dash):{}}
        })
        .to_string(),
    );
    let mut cases = json!([{"name":"dash","check":["a.md"],"files":[{"path":"a.md","text":"a — b"}],
        "expect":[{"rule":dash,"lines":[1]}]}]);
    assert!(
        project
            .policy(cases.clone(), 2)
            .await
            .contains("other/*.md")
    );
    cases[0]["rules"] = json!([dash]);
    project.policy(cases.clone(), 0).await;
    cases[0]["rules"] = json!([dash, rule]);
    assert!(project.policy(cases, 2).await.contains("other/*.md"));

    let mut config: Value = serde_json::from_str(&project.read("omnicaliber.json")).unwrap();
    config["overrides"] = json!([{"files":["a.md"],"rules":{(rule):{"enabled":false}}}]);
    let scoped = json!([{"name":"off","check":["a.md"],"rules":[rule],
        "files":[{"path":"a.md","text":"ok"},{"path":"other/b.md","text":"ok"}],
        "expect":[{"rule":rule,"disabled":true}]}]);
    for base_enabled in [true, false] {
        config["rules"][rule]["enabled"] = json!(base_enabled);
        project.write("omnicaliber.json", &config.to_string());
        let detail = project
            .policy_with_args(scoped.clone(), 0, &["--verbose"])
            .await;
        assert!(
            detail.contains("skipped project/one-action-version"),
            "{detail}"
        );
    }
}

#[tokio::test]
async fn project_policy_reports_one_budget_even_after_worker_failure() {
    let project = Project::new(&both_rules(), FIND_NOTHING);
    project.write("budget.json5", include_str!("../../examples/budget.json5"));
    let cases = json!(["first", "second"].map(|name| json!({
        "name":name, "path":"a.md", "text":"Clean text.",
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[]}]
    })));
    for status in [0, 2] {
        let errors = project
            .policy_with_args(cases.clone(), status, &["--budget", "budget.json5"])
            .await;
        assert_eq!(errors.matches("0 requests, cost $0").count(), 1, "{errors}");
        assert!(!errors.contains("accounted_usd"));
        let preview = project
            .policy_with_args(
                cases.clone(),
                status,
                &["--budget", "budget.json5", "--plan"],
            )
            .await;
        let short = project
            .policy_with_args(
                cases.clone(),
                status,
                &["--budget", "budget.json5", "--plan", "--summary"],
            )
            .await;
        if status == 2 {
            assert!(
                short.contains("requests and cost unknown") && short.contains("INCOMPLETE"),
                "{short}"
            );
            assert!(preview.contains("requests and cost unknown"), "{preview}");
        } else {
            assert!(preview.contains("0 requests estimated at $0"), "{preview}");
        }
        project.worker("result = {'findings': [], 'errors': ['incomplete']}");
    }
}

async fn run_saved(project: &Project, args: &[&str]) -> String {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command
        .current_dir(project.path())
        .args(args)
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success() || (args[0] == "check" && output.status.code() == Some(1)),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}
#[tokio::test]
async fn saved_document_checks_compare_declared_inputs() {
    let body = format!(
        "{FLAG_BAD}
if 'dependencies' in (settings := json.loads(pathlib.Path('state').read_text())):
    result['dependencies'] = settings['dependencies']
result['targets_examined'] = 1
if pathlib.Path('allow').exists():
    result['findings'] = []
"
    );
    let project = Project::new(&both_rules(), &body);
    let save = |name: &'static str, text: &str, state: Value| {
        project.write("a.md", text);
        project.write("state", &state.to_string());
        let project = &project;
        async move { run_saved(project, &["check", "--save-run", name, "a.md"]).await }
    };
    let local = json!({"dependencies":{"values":{}}});
    save("old", "bad", local.clone()).await;
    save("new", "good", local).await;
    let diff = || async {
        let output = run_saved(
            &project,
            &["run-diff", "old", "new", "--output-format", "json"],
        )
        .await;
        serde_json::from_str::<Value>(&output).unwrap()
    };
    let text = || run_saved(&project, &["run-diff", "old", "new"]);
    assert_eq!(diff().await["counts"]["resolved"], 1);
    assert!(text().await.contains("1 resolved"));
    let mut saved: Value = serde_json::from_str(&project.read("new")).unwrap();
    saved["artifacts"][0]["skipped"] = json!([]);
    for (pointer, replacement, reason) in [
        (
            "/inputs/team~1check/primary/snapshot",
            Value::Null,
            "invalid worker primary",
        ),
        (
            "/inputs/team~1check/primary/evaluation/producer",
            Value::Null,
            "missing worker adapter",
        ),
        ("/completed", json!([]), "new incomplete"),
        ("/skipped", json!([{"rule":"team/check"}]), "skipped"),
        ("/failures", json!([{}]), "artifact incomplete"),
    ] {
        let mut broken = saved.clone();
        *broken["artifacts"][0]
            .pointer_mut(pointer)
            .unwrap_or_else(|| panic!("{pointer}: {saved}")) = replacement;
        project.write("new", &broken.to_string());
        assert!(text().await.contains(reason), "{reason}");
    }
    for (state, reason) in [
        (json!({}), "missing worker dependency declaration"),
        (
            json!({"dependencies":{"values":{"year":null}}}),
            "unknown worker dependency",
        ),
        (
            json!({"dependencies":{"values":{"year":"2026"}}}),
            "worker dependency declaration or value changed",
        ),
    ] {
        save("new", "good — text", state).await;
        let result = diff().await;
        assert_eq!(result["counts"]["uncertain"], 1);
        assert_eq!(result["counts"]["new"], 1);
        assert!(result.to_string().contains(reason));
        assert!(text().await.contains(reason));
    }
    let external = |value| json!({"dependencies":{"values":{"file:allow":value}}});
    save("old", "bad", external("absent")).await;
    save("new", "good", external("absent")).await;
    assert_eq!(diff().await["counts"]["resolved"], 1);
    project.write("allow", "");
    save("new", "bad", external("present")).await;
    assert_eq!(diff().await["counts"]["uncertain"], 1);
}

#[tokio::test]
async fn saved_worker_checks_include_the_prose_adapter() {
    let project = Project::new(
        &json!({"formats":{"notes":{"id":"team/notes","options":{}}}}),
        "
if r['export'] == 'notes':
    source = r['source']
    result = {'snapshot':r['snapshot'], 'fragments':[{'text':source, 'span':{'start':0, 'end':len(source)}}]}
    if pathlib.Path('revision').exists():
        result['dependencies'] = {'values':{'revision':pathlib.Path('revision').read_text()}}
else:
    findings = [{'message':'bad word','location':{'kind':'prose','span':{'start':0,'end':3}}}]
    result = {'findings':findings if r['prose']['text'] == 'bad' else [], 'dependencies':{'values':{}}}
",
    );
    project.write("a.notes", "bad");
    project.write("revision", "one");
    run_saved(&project, &["check", "--save-run", "old", "a.notes"]).await;
    project.write("a.notes", "good");
    for (revision, reason) in [
        (Some("one"), "1 resolved"),
        (
            Some("two"),
            "worker dependency declaration or value changed",
        ),
        (None, "missing adapter dependency declaration"),
    ] {
        if let Some(value) = revision {
            project.write("revision", value);
        } else {
            fs::remove_file(project.path().join("revision")).unwrap();
        }
        run_saved(&project, &["check", "--save-run", "new", "a.notes"]).await;
        let text = run_saved(&project, &["run-diff", "old", "new"]).await;
        assert!(text.contains(reason), "{text}");
    }
}

#[tokio::test]
async fn saved_document_checks_follow_baseline_paths() {
    let project = Project::new(
        &both_rules(),
        &format!("{FLAG_BAD}\nresult['dependencies'] = {{'values': {{}}}}"),
    );
    fs::create_dir(project.path().join("subdir")).unwrap();
    for (name, content) in [("base-old", "bad"), ("base-new", "good")] {
        project.write("a.md", content);
        run_saved(
            &project,
            &[
                "check",
                "--save-run",
                name,
                "--write-baseline",
                "baseline.json",
                "subdir/../a.md",
            ],
        )
        .await;
    }
    let baseline = run_saved(&project, &["run-diff", "base-old", "base-new"]).await;
    assert!(baseline.contains("1 resolved"), "{baseline}");
}

#[tokio::test]
async fn project_policy_reports_names_at_their_occurrences() {
    let rule = "omnicaliber/name-sets";
    let project = Project::new(
        &json!({"rules":{(rule):{"options":{"comparisons":[{
            "left":{"file":"registry.py","select":{"keys":"RULES"}},
            "relation":"equal",
            "right":{"file":"names.md","select":{"pattern":"(home|local)"}}
        }]}}}}),
        FIND_NOTHING,
    );
    project.write(
        "registry.py",
        "RULES = {\n    'home': True,\n    'extra': True,\n    'other': True,\n}\n",
    );
    let mut cases = json!([{"name":"drift","path":"names.md","text":"home\n\nlocal",
        "expect":[{"rule":rule,"lines":[3]}]}]);
    let errors = project.policy(cases.clone(), 1).await;
    for detail in [
        "expected lines [3], actual [line 3 error, registry.py:3 error, registry.py:4 error]",
        "\"extra\" is missing",
        "registry.py:3:",
        "\"other\" is missing",
        "registry.py:4:",
    ] {
        assert!(errors.contains(detail), "{errors}");
    }
    cases[0]["expect"][0]["lines"] = json!([3, 3, 4]);
    project.policy(cases.clone(), 1).await;
    cases[0]["expect"] = json!([{"rule":rule,"findings":[
        {"line":3,"severity":"error"},
        {"path":"registry.py","line":3,"severity":"error"},
        {"path":"registry.py","line":4,"severity":"error"}
    ]}]);
    project.policy(cases.clone(), 0).await;
    cases[0]["expect"][0]["findings"][1]["path"] = json!("names.md");
    project.policy(cases, 1).await;
}

#[tokio::test]
async fn project_policy_checks_primary_paths_even_with_one_target() {
    let rule = "omnicaliber/name-sets";
    let side = |file: &str| json!({"file":file,"select":{"pattern":"(PORT|OLD)"}});
    let project = Project::new(
        &json!({"rules":{(rule):{"options":{"comparisons":[{
            "left":side("config.ts"),"relation":"equal","right":side(".env.example")
        }]}}}}),
        FIND_NOTHING,
    );
    for check in [json!(["config.ts"]), json!(["config.ts", ".env.example"])] {
        let mut cases = json!([{"name":"keys","check":check,"files":[
            {"path":"config.ts","text":"env.PORT"},
            {"path":".env.example","text":"PORT=1\nOLD=2"}
        ],"expect":[{"path":"config.ts","rule":rule,"lines":[2]}]}]);
        let errors = project.policy(cases.clone(), 1).await;
        assert!(errors.contains(".env.example:2"), "{errors}");
        cases[0]["expect"][0] = json!({"path":"config.ts","rule":rule,
            "findings":[{"line":2,"severity":"error"}]});
        project.policy(cases.clone(), 1).await;
        if check.as_array().unwrap().len() == 1 {
            cases[0]["expect"][0]["findings"][0]["path"] = json!(".env.example");
        } else {
            let mut failures = cases.clone();
            failures[0]["expect"]
                .as_array_mut()
                .unwrap()
                .push(json!({"path":".env.example","rule":rule,"lines":[]}));
            let errors = project.policy(failures, 1).await;
            assert_eq!(errors.matches("FAIL ").count(), 2, "{errors}");
            assert_eq!(errors.matches(".env.example:2:").count(), 1, "{errors}");
            cases[0]["expect"][0]["path"] = json!(".env.example");
        }
        project.policy(cases, 0).await;
    }
}

#[tokio::test]
async fn project_policy_escapes_messages_on_severity_mismatch() {
    let project = Project::new(
        &json!({"rules":{"team/check":{"severity":"warning"}}}),
        &FLAG_BAD.replace("bad word", r"bad\n\x1b[31mword"),
    );
    let errors = project
        .policy(
            json!([{"name":"level","path":"a.md","text":"bad",
        "expect":[{"rule":"team/check","findings":[{"line":1,"severity":"error"}]}]}]),
            1,
        )
        .await;
    assert!(
        errors.contains("expected [line 1 error], actual [line 1 warning]"),
        "{errors}"
    );
    assert!(
        errors.contains(r"a.md:1:1 warning: bad\n\u{1b}[31mword"),
        "{errors}"
    );
    assert_eq!(errors.lines().count(), 1);
}

#[tokio::test]
async fn project_policy_distinguishes_levels_exemptions_and_silence() {
    let dash = "omnicaliber/no-em-dash";
    let project = Project::new(
        &json!({"rules":{(dash):{"severity":"warning"},"team/check":{}},
        "overrides":[{"files":["articles/*.md"],"rules":{(dash):{"severity":"error"}}},
                     {"files":["transcripts/*.md"],"rules":{(dash):{"enabled":false}}}]}),
        FLAG_BAD,
    );
    let cases = json!([
        {"name":"article","path":"articles/a.md","text":"one — two — three\n\nfour — five",
         "expect":[{"rule":dash,"findings":[{"line":3,"severity":"error"},{"line":1,"severity":"error"},{"line":1,"severity":"error"}]}]},
        {"name":"transcript","path":"transcripts/a.md","text":"bad — word",
         "expect":[{"rule":dash,"disabled":true},{"rule":"team/check","lines":[1]}]}
    ]);
    project.policy(cases.clone(), 0).await;
    let mut wrong = cases.clone();
    wrong[0]["path"] = json!("a.md");
    wrong[1]["path"] = json!("b.md");
    let errors = project.policy(wrong, 1).await;
    for detail in ["1 error", "1 warning", "expected disabled"] {
        assert!(errors.contains(detail), "{errors}");
    }
    let mut empty = cases.clone();
    empty[0]["expect"][0]["findings"] = json!([]);
    assert!(project.policy(empty, 2).await.contains(r#""lines": []"#));
    let mut fewer = cases.clone();
    fewer[0]["expect"][0]["findings"]
        .as_array_mut()
        .unwrap()
        .pop();
    project.policy(fewer, 1).await;
    let mut clean = cases[1].clone();
    clean["expect"] = json!([{"rule":dash,"disabled":true}]);
    clean["text"] = json!("Clean.");
    for path in ["clean.md", "skip.json"] {
        clean["path"] = json!(path);
        project.policy(json!([clean]), 1).await;
    }
    clean["expect"][0]["rule"] = json!("team/typo");
    assert!(
        project
            .policy(json!([clean]), 2)
            .await
            .contains("unknown rule")
    );
    clean["expect"][0]["lines"] = json!([]);
    assert!(
        project
            .policy(json!([clean]), 2)
            .await
            .contains("exactly one")
    );
}

#[tokio::test]
async fn project_policy_checks_scope_even_when_both_documents_are_clean() {
    let mut config: Value =
        serde_json::from_str(include_str!("../../examples/adr-scope.json")).unwrap();
    let suite: Value =
        serde_json::from_str(include_str!("../../examples/adr-scope-suite.json")).unwrap();
    let cases = &suite["cases"];
    let project = Project::new(&config, FIND_NOTHING);
    project.policy(cases.clone(), 0).await;
    for (key, value) in [("lines", json!([])), ("disabled", json!(true))] {
        let mut wrong = cases.clone();
        wrong[0]["expect"][0] = json!({"rule":"omnicaliber/required-sections",(key):value});
        project.policy(wrong, 1).await;
    }
    config["overrides"][0]["files"] = json!(["adrs/*.md"]);
    project.write("omnicaliber.json", &config.to_string());
    let errors = project.policy(cases.clone(), 1).await;
    assert!(
        errors.contains("expected out of scope for adrs/README.md"),
        "{errors}"
    );
    let mut clean = cases.clone();
    clean[0]["expect"] = cases[1]["expect"].clone();
    project.policy(clean, 0).await;
}

#[tokio::test]
async fn project_policy_rejects_disabled_skipped_and_unknown_scope_claims() {
    let dash = "omnicaliber/no-em-dash";
    let project = Project::new(
        &json!({"rules":{(dash):{}},
        "overrides":[{"files":["off.md"],"rules":{(dash):{"enabled":false}}}]}),
        FIND_NOTHING,
    );
    let case = |path: &str, rule: &str| {
        json!({"name":path,"path":path,"text":"[]",
        "expect":[{"rule":rule,"out_of_scope":true}]})
    };
    let errors = project
        .policy(json!([case("off.md", dash), case("skip.json", dash)]), 1)
        .await;
    assert_eq!(errors.matches(r#""disabled": true"#).count(), 1, "{errors}");
    for path in ["off.md", "skip.json"] {
        assert!(
            errors.contains(&format!("expected out of scope for {path}")),
            "{errors}"
        );
    }
    project.write("omnicaliber.json", r#"{"rules":{}}"#);
    project
        .policy(
            json!([case(
                "default.md",
                "omnicaliber/front-matter-truncated-value"
            )]),
            1,
        )
        .await;
    project.policy(json!([case("opt-in.md", dash)]), 0).await;
    for invalid in [json!(false), json!(null)] {
        let mut wrong = case("a.md", dash);
        wrong["expect"][0]["out_of_scope"] = invalid;
        project.policy(json!([wrong]), 2).await;
    }
    let mut mixed = case("a.md", dash);
    mixed["expect"][0]["disabled"] = json!(true);
    project.policy(json!([mixed]), 2).await;
    let mut stopped = case("a.md", dash);
    stopped["stop"] = json!({"rule":dash,"status":"failed","reason_contains":"missing"});
    project.policy(json!([stopped]), 2).await;

    let failing = Project::new(
        &both_rules(),
        "result = {'findings': [], 'errors': ['cannot read input']}",
    );
    for rule in ["team/code", "team/typo"] {
        let errors = failing.policy(json!([case("a.md", rule)]), 2).await;
        assert!(errors.contains("cannot read input"), "{errors}");
        assert_eq!(
            errors.contains("unknown rule"),
            rule == "team/typo",
            "{errors}"
        );
    }
}

#[tokio::test]
async fn project_policy_checks_the_only_failure_and_surviving_findings() {
    let project = Project::new(
        &both_rules(),
        "result = {'findings': [], 'errors': ['cannot start parser: bad-header: missing title']}",
    );
    let cases = json!([{"name":"malformed","path":"a.md","text":"Hello — world","rules":["team/check","omnicaliber/no-em-dash"],
        "stop":{"rule":"team/check","status":"failed","reason_contains":"bad-header"},
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[1]}]}]);
    let detail = project.policy(cases.clone(), 0).await;
    assert!(
        detail.contains("EXPECTED STOP") && detail.contains("missing title"),
        "{detail}"
    );
    let mut wrong = cases[0].clone();
    wrong["name"] = json!("wrong level");
    wrong["expect"][0] =
        json!({"rule":"omnicaliber/no-em-dash","findings":[{"line":2,"severity":"error"}]});
    let mixed = project.policy(json!([cases[0], wrong]), 1).await;
    assert_eq!(mixed.matches("FAIL ").count(), 1, "{mixed}");
    assert!(
        mixed.contains("FAIL wrong level")
            && mixed.contains("expected [line 2 error], actual [line 1 warning]"),
        "{mixed}"
    );
    assert!(!mixed.contains("INCOMPLETE"), "{mixed}");
    for (key, value) in [
        ("rule", "omnicaliber/no-em-dash"),
        ("status", "inconclusive"),
        ("reason_contains", "bad-footer"),
    ] {
        let mut wrong = cases.clone();
        wrong[0]["stop"][key] = json!(value);
        project.policy(wrong, 2).await;
    }
    project.worker("result = {'findings': [], 'errors': ['bad-header', 'second failure']}");
    project.policy(cases.clone(), 2).await;
    project.worker(FIND_NOTHING);
    project.policy(cases.clone(), 1).await;
    let mut manifest: Value = serde_json::from_str(&project.read("plugin.json")).unwrap();
    manifest["command"] = json!(["./bad-header-missing"]);
    project.write("plugin.json", &manifest.to_string());
    project.policy(cases, 2).await;
}

#[tokio::test]
async fn plugin_suite_matches_a_worker_error_and_a_finding_together() {
    let project = Project::new(
        &json!({"rules":{"team/check":{"severity":"warning"}}}),
        &format!(
            "{FLAG_BAD}\nif 'broken' in text: result['errors'] = ['bad-header: title required']"
        ),
    );
    let mut cases = json!([
        {"name":"control","rule":"team/check","path":"a.md","text":"OK"},
        {"name":"missing title","rule":"team/check","path":"a.md","text":"broken bad",
         "stop":{"rule":"team/check","status":"failed","reason_contains":"bad-header"},
         "expect":[{"finding":"team/check","substring":"bad","severity":"warning"}]}
    ]);
    for status in [0, 1, 2] {
        project.write(
            "cases.json",
            &json!({"config":"omnicaliber.json","cases":cases}).to_string(),
        );
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(project.path())
                .args(["plugin", "test-suite", "cases.json"])
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("plugin suite timed out")
        .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        if status == 0 {
            assert!(
                stdout.contains("expected stop:") && stdout.contains("title required"),
                "{stdout}"
            );
            assert!(!stdout.contains("fixture failed"), "{stdout}");
            cases[1]["expect"][0]["severity"] = json!("error");
        } else if status == 1 {
            assert!(
                stdout.contains("severity=error") && stdout.contains("severity=warning"),
                "{stdout}"
            );
            cases[1]["fixed"] = json!("fixed");
        }
    }
}

#[tokio::test]
async fn project_policy_requires_the_reported_input_and_target() {
    let project = Project::new(
        &json!({"rules":{"team/terms":{}}}),
        &format!(
            "{FIND_NOTHING}
f = r['inputs']['terms']
result['outcomes'] = [dict(input='terms',identity=f['identity'],target=f['headings'][0]['id'],
                           status='inconclusive',reason='ambiguous title')]"
        ),
    );
    let mut manifest: Value = serde_json::from_str(&project.read("plugin.json")).unwrap();
    manifest["rules"]["terms"]["inputs"]["terms"]
        .as_object_mut()
        .unwrap()
        .remove("source");
    project.write("plugin.json", &manifest.to_string());
    let cases = json!([{"name":"uncertain title","path":"a.md","text":"# First\n\n# Second\n",
        "stop":{"rule":"team/terms","status":"inconclusive","input":"terms",
                "target":"heading-0","reason_contains":"ambiguous"}}]);
    project.policy(cases.clone(), 0).await;
    for (field, value) in [
        ("input", "other"),
        ("target", "heading-9"),
        ("status", "failed"),
    ] {
        let mut wrong = cases.clone();
        wrong[0]["stop"][field] = json!(value);
        project.policy(wrong, 2).await;
    }
}

#[tokio::test]
async fn project_policy_distinguishes_missing_peers_from_empty_results() {
    let rule = "omnicaliber/name-sets";
    let dash = "omnicaliber/no-em-dash";
    let side = |file: &str| json!({"file":file,"select":{"pattern":"GET (/[ab])"}});
    let project = Project::new(
        &json!({"rules":{(dash):{},(rule):{"options":{"comparisons":[{
            "left":side("specs/*.md"),"relation":"equal","right":side("app.ts")
        }]}}}}),
        FIND_NOTHING,
    );
    fs::create_dir(project.path().join("specs")).unwrap();
    let mut cases = json!([{"name":"missing peer","path":"specs/a.md","text":"GET /a —",
        "rules":[rule,dash],"expect":[{"rule":rule,"lines":[5]}]}]);
    let log = project.policy(cases.clone(), 2).await;
    assert_eq!(log.matches("INCOMPLETE ").count(), 1, "{log}");
    assert!(
        log.contains("app.ts")
            && log.contains("UNASSESSED missing peer (specs/a.md): omnicaliber/name-sets"),
        "{log}"
    );
    assert!(
        !log.contains("FAIL ") && !log.contains("actual []"),
        "{log}"
    );

    cases[0]["expect"] = json!([{"rule":rule,"lines":[5]}, {"rule":dash,"lines":[2]}]);
    let log = project.policy(cases.clone(), 2).await;
    assert_eq!(log.matches("FAIL ").count(), 1, "{log}");
    assert!(
        log.contains("expected lines [2], actual [1]") && log.contains("UNASSESSED"),
        "{log}"
    );
    cases[0]["expect"] = json!([{"rule":dash,"lines":[1]}]);
    cases[0]["stop"] = json!({"rule":rule,"status":"failed","reason_contains":"app.ts"});
    assert!(
        project
            .policy(cases.clone(), 0)
            .await
            .contains("EXPECTED STOP")
    );
    cases[0]["stop"]["reason_contains"] = json!("wrong cause");
    let log = project.policy(cases.clone(), 2).await;
    assert!(
        log.contains("wrong cause") && log.contains("INCOMPLETE"),
        "{log}"
    );

    assert_eq!(log.matches("file does not exist").count(), 1, "{log}");
    cases[0].as_object_mut().unwrap().remove("stop");
    cases[0]["expect"] = json!([{"rule":rule,"lines":[5]}]);
    project.write("app.ts", "GET /a");
    let log = project.policy(cases.clone(), 1).await;
    assert!(
        log.contains("expected lines [5], actual []") && !log.contains("UNASSESSED"),
        "{log}"
    );

    let partial = Project::new(
        &json!({"rules":{(dash):{},(rule):{"options":{"comparisons":[
            {"left":side("specs/*.md"),"relation":"equal","right":side("app.ts")},
            {"left":side("specs/*.md"),"relation":"equal","right":side("other.ts")}
        ]}}}}),
        FIND_NOTHING,
    );
    fs::create_dir(partial.path().join("specs")).unwrap();
    partial.write("other.ts", "no routes");
    let log = partial.policy(cases, 2).await;
    assert!(
        log.contains("UNASSESSED") && log.contains("/a") && log.contains("other.ts"),
        "{log}"
    );
}

#[tokio::test]
async fn project_policy_checks_survivors_of_a_matched_stop_beside_an_unexpected_stop() {
    let rule = "omnicaliber/name-sets";
    let project = Project::new(
        &json!({"rules":{"team/check":{}, (rule):{"options":{"comparisons":[{
            "left":{"file":"a.md","select":{"pattern":"(bad)"}}, "relation":"equal",
            "right":{"file":"app.ts","select":{"pattern":"(bad)"}}
        }]}}}}),
        &format!("{FLAG_BAD}\nresult['errors'] = ['bad-header']"),
    );
    let cases = json!([{"name":"mixed","path":"a.md","text":"bad",
        "stop":{"rule":"team/check","status":"failed","reason_contains":"bad-header"},
        "expect":[{"rule":"team/check","lines":[2]},{"rule":rule,"lines":[5]}]}]);
    let log = project.policy(cases, 2).await;
    assert!(
        log.contains("team/check: expected lines [2], actual [1]") && log.contains("bad word"),
        "{log}"
    );
    assert!(
        log.contains("UNASSESSED mixed (a.md): omnicaliber/name-sets"),
        "{log}"
    );
}

#[tokio::test]
async fn project_policy_matches_both_empty_selectors() {
    let rule = "omnicaliber/name-sets";
    let side =
        |file: &str| json!({"file":file,"select":{"pattern":"(version)"},"require_match":true});
    let project = Project::new(
        &json!({"rules":{rule:{"enabled":true,"options":{"comparisons":[
            {"left":side("a.md"),"relation":"equal","right":side("b.md")}
        ]}}}}),
        FIND_NOTHING,
    );
    let stop = |reason: &str| json!({"rule":rule,"status":"failed","reason_contains":reason});
    let cases = json!([{"name":"empty","check":["a.md"],"rules":[rule],
        "files":[{"path":"a.md","text":"other-hook"},{"path":"b.md","text":"other-hook"}],
        "stop":[stop("comparisons[0].right"),stop("comparisons[0].left")]}]);
    assert!(
        project
            .policy(cases.clone(), 0)
            .await
            .contains("EXPECTED STOP")
    );
    for index in 0..2 {
        let mut repaired = cases.clone();
        repaired[0]["files"][index]["text"] = json!("version");
        let detail = project.policy(repaired, 2).await;
        assert!(
            detail.contains("expected omnicaliber/name-sets"),
            "{detail}"
        );
    }
    for (key, value) in [("status", "inconclusive"), ("reason_contains", "missing")] {
        let mut wrong = cases.clone();
        wrong[0]["stop"][0][key] = json!(value);
        let detail = project.policy(wrong, 2).await;
        assert!(
            detail.contains("unexpected stop: actual")
                && detail.contains("comparisons[0].right")
                && detail.contains("expected omnicaliber/name-sets"),
            "{detail}"
        );
    }
    let mut unexpected = cases.clone();
    unexpected[0]["stop"].as_array_mut().unwrap().pop();
    let log = project.policy(unexpected, 2).await;
    assert!(
        log.contains("INCOMPLETE")
            && log.contains("unexpected stop: actual omnicaliber/name-sets Failed"),
        "{log}"
    );
    let mut overlap = cases;
    overlap[0]["stop"][0] = stop("require_match selected 0 names");
    project.policy(overlap, 0).await;
}

#[tokio::test]
async fn project_policy_counts_worker_errors_and_still_checks_findings() {
    let project = Project::new(
        &both_rules(),
        "result = {'findings': [], 'errors': ['left', 'right']}",
    );
    let stop =
        |reason: &str| json!({"rule":"team/check","status":"failed","reason_contains":reason});
    let mut cases = json!([{"name":"two","path":"a.md","text":"Hello — world",
        "rules":["team/check","omnicaliber/no-em-dash"],"stop":[stop("left"),stop("right")],
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[1]}]}]);
    project.policy(cases.clone(), 0).await;
    cases[0]["expect"][0]["lines"] = json!([2]);
    project.policy(cases.clone(), 1).await;
    cases[0]["expect"][0]["lines"] = json!([1]);
    project.worker("result = {'findings': [], 'errors': ['left', 'left']}");
    let detail = project.policy(cases.clone(), 2).await;
    assert!(
        detail.contains("reason containing \"right\"")
            && detail.contains("unexpected stop: actual team/check Failed with reason \"left\""),
        "{detail}"
    );
    project.worker("result = {'findings': [], 'errors': ['right', 'left', 'other']}");
    let detail = project.policy(cases.clone(), 2).await;
    assert!(
        detail.contains("unexpected stop: actual team/check Failed with reason \"other\""),
        "{detail}"
    );
    cases[0]["stop"] = json!([]);
    assert!(
        project
            .policy(cases, 2)
            .await
            .contains("at least one assertion")
    );
}

#[test]
fn markdown_tree_groups_only_requesting_rules() {
    let project = Project::new(
        &json!({"rules":{"team/tree":{}, "team/outline":{}, "team/code":{}}}),
        r"
source = r['source'].encode()
if r['export'] == 'code':
    assert 'markdown_tree' not in r
    start = source.rindex(b'bad')
    result = {'findings':[{'message':'plain','location':{'kind':'source','span':{'start':start,'end':start+3}}}]}
else:
    assert len(r['checks']) == 2
    nodes = r['markdown_tree']
    assert nodes[0]['kind'] == 'document' and nodes[1]['level'] == 2
    assert {'item','inline_code','fenced_code','table_cell'} <= {n['kind'] for n in nodes}
    excluded = []
    found = []
    for node in nodes:
        skip = node['kind'] in ('block_quote','fenced_code','indented_code')
        excluded.append(skip or ('parent' in node and excluded[node['parent']]))
        span = node['span']
        if not excluded[-1] and node['kind']=='text' and source[span['start']:span['end']] == b'bad':
            found.append({'message':'outside','location':{'kind':'source','span':span}})
    assert len(found)==1 and found[0]['location']['span']['start']==source.rindex(b'bad')
    result = {'findings':found}
",
    );
    project.write("page.md", "## 🐝\r\n\r\n> wrapped\r\nbad\r\n\r\n- ⛄ \x60bad\x60\r\n\r\n~~~\r\nbad\r\n~~~\r\n\r\n| A |\r\n|---|\r\n| bad |\r\n");
    let run = project.json(&["page.md"]);
    assert_eq!(run.code, Some(1), "{} {}", run.stderr, run.stdout);
    assert_eq!(run.rules().len(), 3);
    for (file, text) in [("broken.md", "---\n[bad\n---\nbad"), ("other.txt", "bad")] {
        project.write(file, text);
        let failed = project.json(&[file]);
        assert_eq!(failed.code, Some(2), "{}", failed.stdout);
        assert_eq!(failed.rules(), ["team/code"]);
    }
}

#[tokio::test]
async fn markdown_tree_preserves_link_uses_and_effective_definitions() {
    let project = Project::new(
        &json!({"rules":{"team/tree":{}}}),
        r"
source = r['source'].encode()
def raw(span):
    return source[span['start']:span['end']].decode()
nodes = r['markdown_tree']
links = [n for n in nodes if 'destination' in n]
assert [(n['kind'], n['link_kind'], n['destination']) for n in links] == [
    ('link', 'inline', 'gone.md'),
    ('image', 'inline', 'a(b)&c'),
    ('link', 'reference', 'one&two'),
    ('image', 'collapsed', 'one&two'),
    ('link', 'shortcut', 'one&two'),
    ('link', 'inline', ''),
    ('link', 'autolink', 'https://example.invalid/'),
    ('link', 'email', 'a@example.org'),
], links
assert [raw(n['span']) for n in links[:5]] == [
    '[bad](gone.md)', r'![x](a\(b\)&amp;c)', '[a][ID]', '![id][]', '[id]'], [raw(n['span']) for n in links]
assert [raw(n['definition_span']) for n in nodes if 'definition_span' in n] == [
    '[Id]: one&amp;two'] * 3, links
result = {'findings':[{'message':'retired page','location':{'kind':'source','span':n['span']}}
                      for n in links if n['destination']=='gone.md']}
",
    );
    let source = r"---
name: page
---
🐝 \`[bad](gone.md)\` ![x](a\(b\)&amp;c)
[a][ID] ![id][] [id] [missing] [empty]()
<https://example.invalid/> <a@example.org>
`[sample](gone.md)`

    [sample](gone.md)

~~~
[sample](gone.md)
~~~

[Id]: one&amp;two
[id]: ignored
";
    project.write("page.md", source);
    project.write("llms.txt", source);
    for (args, status) in [
        (&["page.md"][..], 1),
        (&["llms.txt"], 2),
        (&["--format", "markdown", "llms.txt"], 1),
    ] {
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(project.path())
                .args(["check", "--no-env-file", "--output-format", "json"])
                .args(args)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("Markdown worker timed out")
        .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        if status == 1 {
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let findings = report["artifacts"][0]["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1);
            assert_eq!(findings[0]["rule_id"], "team/tree");
        }
    }
}

#[test]
fn markdown_tree_collection_marks_unavailable_members_incomplete() {
    let project = Project::new(
        &json!({"rules":{"team/pages":{"sets":{"pages":{"files":["*.md"]}}}}}),
        r"
if r['operation'] == 'collect':
    assert r['markdown_tree'][1]['kind'] == 'heading'
    result = {'facts':[]}
else:
    result = {'findings':[]}
",
    );
    project.write("page.md", "# A");
    let run = project.json(&["page.md"]);
    assert_eq!(run.code, Some(0), "{} {}", run.stderr, run.stdout);
    project.write("broken.md", "---\na: [");
    let failed = project.json(&["page.md"]);
    assert_eq!(failed.code, Some(2), "{}", failed.stdout);
}

#[test]
fn markdown_tree_negotiation_requires_source_and_a_known_version() {
    let project = Project::new(&json!({"rules":{"team/tree":{}}}), FIND_NOTHING);
    project.write("page.md", "# Team");
    let mut manifest: Value = serde_json::from_str(&project.read("plugin.json")).unwrap();
    for requires in [
        json!(["markdown_tree@1"]),
        json!(["source", "markdown_tree@1", "data"]),
        json!(["source", "markdown_tree@2"]),
        json!(["source", "markdown_tree@1", "markdown_tree@1"]),
    ] {
        manifest["rules"]["tree"]["requires"] = requires;
        project.write("plugin.json", &manifest.to_string());
        let run = project.json(&["page.md"]);
        assert_eq!(run.code, Some(2), "{}", run.stdout);
        assert!(
            run.stderr.contains("unsupported capability requirements"),
            "{}",
            run.stderr
        );
    }
    manifest["rules"]["tree"]["requires"] = json!(["source", "markdown_tree@1"]);
    manifest["rules"]["pages"]["sets"]["pages"]["requires"] =
        json!(["source", "markdown_tree@1", "data"]);
    project.write("plugin.json", &manifest.to_string());
    let run = project.json(&["page.md"]);
    assert_eq!(run.code, Some(2), "{}", run.stdout);
    assert!(run.stderr.contains("sets.pages"), "{}", run.stderr);
}

#[tokio::test]
async fn projected_commands_keep_runbook_locations_and_policy() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/plugins/commands.json");
    let project = Project::new(
        &json!({
            "plugins": [{"manifest": manifest, "version": "1.0.0"}],
            "rules": {"commands/check": {}}
        }),
        FIND_NOTHING,
    );
    let source = include_str!("../../examples/plugins/commands.md");
    let spelling = r"--fo\u0072ce";
    let start = source.find(spelling).unwrap();
    project.write("book.md", source);

    let run = async |format: &str, extra: &[&str]| {
        let args = [
            &[
                "check",
                "--worker-cache",
                "store",
                "--worker-cache-scope",
                "demo",
                "--output-format",
                format,
            ][..],
            extra,
            &["book.md"],
        ]
        .concat();
        run_saved(&project, &args).await
    };
    let report = async |format: &str, extra: &[&str]| {
        serde_json::from_str::<Value>(&run(format, extra).await).unwrap()
    };
    let text = run("text", &[]).await;
    assert!(
        text.contains("book.md:4:") && text.contains("json-command-v1"),
        "{text}"
    );
    run("text", &["--fix"]).await;
    let json = report("json", &[]).await;
    let artifact = &json["artifacts"][0];
    assert_eq!(artifact["path"], "book.md");
    let fragment = &artifact["findings"][0]["fragments"][0];
    assert_eq!(fragment["excerpt"], spelling);
    assert_eq!(fragment["span"], json!(start..start + spelling.len()));
    assert_eq!(project.read("book.md"), source);
    let sarif = report("sarif", &[]).await;
    let physical = &sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"];
    assert_eq!(physical["artifactLocation"]["uri"], "book.md");
    assert_eq!(
        physical["region"],
        json!({"startLine":4,"byteOffset":start,"byteLength":spelling.len()})
    );

    run("text", &["--write-baseline", "accepted.json"]).await;
    let accepted = report("json", &["--baseline", "accepted.json"]).await;
    assert_eq!(accepted["artifacts"][0]["findings"], json!([]));
    let directive = "<!-- omnicaliber-disable-next-line commands/check: demonstration -->\n";
    project.write(
        "book.md",
        &format!("{directive}run: \"deploy 🚀 {spelling}\"\n"),
    );
    let suppressed = report("json", &[]).await;
    assert_eq!(suppressed["artifacts"][0]["findings"], json!([]));

    project.write("book.md", "# Empty runbook\n");
    let whole = report("sarif", &[]).await;
    let location = &whole["runs"][0]["results"][0]["locations"][0];
    assert_eq!(
        location["physicalLocation"]["artifactLocation"]["uri"],
        "book.md"
    );
    assert!(location["physicalLocation"].get("region").is_none());
    assert_eq!(
        location["properties"]["evidence"]["precision"],
        "WholeArtifact"
    );
}
