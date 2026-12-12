//! Worker rules in the main command: one run, one report, and one exit status
//! for built-in and worker rules (ADR 0058).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

/// Reports each `bad` in the prose it receives, and logs each start.
const FLAG_BAD: &str = "
open('started', 'a').write(r['export'] + '\\n')
text = r['prose']['text']
found = [i for i in range(len(text)) if text.startswith('bad', i)]
span = lambda i: {'start': len(text[:i].encode()), 'end': len(text[:i + 3].encode())}
result = {'findings': [{'message': 'bad word', 'span': span(i)} for i in found]}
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
        project.write("omnicaliber.json", &base.to_string());
        let options = json!({"type": "object", "additionalProperties": false});
        project.write(
            "plugin.json",
            &json!({
                "protocol": 1, "id": "team", "version": "1.0.0",
                "command": ["python3", "./worker.py"],
                "rules": {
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
        self.write(
            "worker.py",
            &format!(
                "import json, pathlib, sys\nr = json.load(sys.stdin)\n{body}\n\
                 print(json.dumps({{'protocol': 1, 'id': 'team', 'version': '1.0.0', 'result': result}}))\n"
            ),
        );
    }
    fn run(&self, args: &[&str]) -> Run {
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
        ("result = {'findings': 'none'}", "team/check"),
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

#[test]
fn directives_in_code_comments_hide_findings_on_that_comment() {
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
    assert_eq!(run.rules(), ["team/comments"], "{}", run.stderr);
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
        run.stderr
            .lines()
            .filter(|line| line.contains("missing.md"))
            .count(),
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
    let run = project.json(&["a.md", "b.json"]);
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
    let run = project.json(&["guides/a.md"]);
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
        "if r['operation'] == 'report':\n    result = {{'text': 'RENDERED ' + r['report']['gate'] + '\\n'}}\nelse:\n{}",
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
        (Some(1), "RENDERED findings\n")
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
    let plan = project.run(&["--plan", "--budget", "budget.json5", "a.md"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    let report = plan.report();
    assert_eq!(
        report["unpriced_worker_rules"],
        json!([{"rule": "team/model", "files": 1, "estimated_usd": null}])
    );
    assert_eq!(report["estimated_usd"], Value::Null);
    assert_eq!(project.read("started"), "");
}

#[test]
fn fix_passes_include_worker_and_built_in_rules() {
    let replace = FLAG_BAD.replace(
        "'span': span(i)}",
        "'span': span(i), 'fix': {'safety': 'safe', 'edits': [{'span': span(i), 'replacement': 'good'}]}}",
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
    project.write("page.mdx", "A bad word.\n");
    project.write("page.md", "A bad word.\n");
    let run = project.json(&["README", "page.mdx", "page.md"]);
    assert_eq!(run.rules(), ["team/check"], "{}", run.stderr);
    for message in ["no file extension", "unknown file extension `.mdx`"] {
        assert!(run.stderr.contains(message), "{}", run.stderr);
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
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
    let run = project.run(&["describe", "a.md"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report = run.report();
    let rules = report["files"][0]["rules"].as_array().unwrap();
    let rule = |id: &str| rules.iter().find(|rule| rule["id"] == id).unwrap();
    let check = rule("team/check");
    assert_eq!(check["plugin"], json!({"id": "team", "version": "1.0.0"}));
    assert_eq!(
        (&check["severity"], &check["blocks"]),
        (&json!("warning"), &json!(false))
    );
    for absent in ["analysis", "summary", "rationale", "fix", "unavailable"] {
        assert!(check.get(absent).is_none(), "{check}");
    }
    assert_eq!(rule("team/model")["requires_remote_model"], true);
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
        let run = project.run(&["describe", "--output-format", format, "a.md"]);
        assert!(run.stdout.contains(expected), "{}", run.stdout);
    }
    let explained = project.run(&["--explain", "team/check"]);
    assert_eq!(explained.code, Some(2));
    assert!(
        explained.stderr.contains("omnicaliber describe"),
        "{}",
        explained.stderr
    );
    assert_eq!(project.read("started"), "");
}
