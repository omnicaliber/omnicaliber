//! Source code and adapter-read formats in the main command.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::{fs, io::Write as _, path::Path, process::Command, process::Stdio};

/// Reads the text after `text: ` on each line, and records that it ran.
const ADAPTER: &str = r#"
pathlib.Path("ran").touch()
request = r
source = request["source"]
if "fail" in source:
    sys.exit("adapter failed")
result = {"snapshot": request["snapshot"]}
def spans():
    offset = 0
    for line in source.splitlines(keepends=True):
        size = len(line.encode())
        if line.startswith("text: "):
            text = line[6:].rstrip("\n")
            yield text, offset + 6, offset + 6 + len(text.encode()), offset
        offset += size
if request["operation"] == "adapt":
    result["fragments"] = [
        {"text": text, "span": {"start": start, "end": end}}
        for text, start, end, _ in spans()
    ]
else:
    result["errors"] = []
    result["comments"] = [
        {
            "span": {"start": line, "end": end},
            "fragments": [{"text": text, "span": {"start": start, "end": end}}],
            "context": None,
            "context_complete": False,
            "documentation": False,
        }
        for text, start, end, line in spans()
    ]
"#;

struct Project(tempfile::TempDir);

impl Project {
    /// A project whose `notes` files use an adapter with these capabilities.
    fn adapted(provides: &Value, rules: &Value) -> Self {
        let project = Self::new(&json!({
            "plugins": [{"manifest": "notes.json", "version": "1.0.0"}],
            "formats": {"notes": {"id": "notes/text", "options": {}}},
            "rules": rules,
        }));
        project.write(
            "notes.json",
            &json!({
                "protocol": 2, "id": "notes", "version": "1.0.0",
                "command": ["python3", "./adapter.py"],
                "adapters": {"text": {"provides": provides, "options_schema": {"type": "object"}}}
            })
            .to_string(),
        );
        project.write("adapter.py", &common::worker("notes", ADAPTER));
        project
    }

    fn new(config: &Value) -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        project.write(
            "omnicaliber.json",
            &common::only(config.clone()).to_string(),
        );
        project
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.path().join(name), text).unwrap();
    }

    fn adapt_python(&self) {
        let config = self.path().join("omnicaliber.json");
        let mut policy: Value =
            serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
        policy["formats"] = json!({"py": policy["formats"]["notes"]});
        fs::write(config, policy.to_string()).unwrap();
    }

    fn ran(&self) -> bool {
        fs::remove_file(self.path().join("ran")).is_ok()
    }

    /// Exit status, stdout, and stderr.
    fn run(&self, arguments: &[&str], input: &str) -> (Option<i32>, String, String) {
        self.invoke(&[&["check"][..], arguments].concat(), input)
    }

    fn invoke(&self, arguments: &[&str], input: &str) -> (Option<i32>, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(self.path())
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A run that fails before it reads stdin closes the pipe.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn report(&self, arguments: &[&str], input: &str) -> (Option<i32>, Value) {
        let arguments = [arguments, &["--output-format", "json"]].concat();
        let (status, output, error) = self.run(&arguments, input);
        let report = serde_json::from_str(&output)
            .unwrap_or_else(|parse| panic!("{parse}: {output}\n{error}"));
        (status, report)
    }
}

/// The path and cited text of each finding.
fn cited(report: &Value) -> Vec<(String, String)> {
    report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|artifact| {
            let path = artifact["path"].as_str().unwrap();
            artifact["findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |finding| {
                    assert!(finding["derivations"].is_null(), "{finding}");
                    assert!(finding["fix"].is_null(), "{finding}");
                    let excerpt = finding["fragments"][0]["excerpt"].as_str().unwrap();
                    (path.to_owned(), excerpt.to_owned())
                })
        })
        .collect()
}

#[test]
fn code_files_are_checked_through_their_comments() {
    let project = Project::new(&json!({"rules": {
        "omnicaliber/no-em-dash": {"severity": "error"},
        "omnicaliber/heading-increment": {},
    }}));
    let source = "# café — comment\nvalue = \"string — literal\"\n";
    project.write("a.py", source);
    let expected = [("a.py".to_owned(), "\u{2014}".to_owned())];

    let (status, report) = project.report(&["a.py"], "");
    assert_eq!(status, Some(1), "{report}");
    assert_eq!(cited(&report), expected);
    let skipped = report["artifacts"][0]["skipped"].to_string();
    assert!(skipped.contains("does not check code comments"), "{report}");

    // Stdin has no extension, so it needs the name of the language.
    let (_, report) = project.report(&["--format", "python", "-"], source);
    assert_eq!(cited(&report).len(), 1, "{report}");

    // Comments have no fixes, so fixing leaves the file alone.
    let (status, _, error) = project.run(&["--fix", "a.py"], "");
    assert_eq!(status, Some(1), "{error}");
    assert_eq!(
        fs::read_to_string(project.path().join("a.py")).unwrap(),
        source
    );

    // A file gets the same rules and findings when a directory or glob finds it.
    for input in [".", "*.py"] {
        let (status, report) = project.report(&[input], "");
        assert_eq!(status, Some(1), "{report}");
        assert_eq!(cited(&report), expected, "{input}");
    }
}

#[test]
fn code_syntax_errors_keep_the_findings_around_them() {
    let project =
        Project::new(&json!({"rules": {"omnicaliber/no-em-dash": {"severity": "error"}}}));
    project.write("a.rs", "// one — two\nfn broken( {\n");
    let (status, report) = project.report(&["a.rs"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(cited(&report).len(), 1, "{report}");
    let (_, _, error) = project.run(&["a.rs"], "");
    assert!(error.contains("a.rs:2:"), "{error}");

    project.write("a.ts", "// one — two\r\nconst é = ;\n");
    let (status, report) = project.report(&["a.ts"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(cited(&report).len(), 1, "{report}");
    let (_, _, error) = project.run(&["a.ts"], "");
    assert!(error.contains("a.ts:2:12:"), "{error}");
}

#[test]
fn typescript_definitions_allow_ambient_constants() {
    let project = Project::new(&json!({"rules":{"omnicaliber/no-em-dash":{}}}));
    project.write("limits.d.ts", "const max: number;\n");
    let (status, report) = project.report(&["limits.d.ts"], "");
    assert_eq!(status, Some(0), "{report}");
    let (status, report) = project.report(&["--format", "typescript", "limits.d.ts"], "");
    assert_eq!(status, Some(2), "{report}");
}

#[test]
fn nested_declare_does_not_block_comment_checks_in_definition_files() {
    let project = Project::new(&json!({"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}));
    let source = "declare module \"vendor\" {\n  // one — two\n  declare class Widget {}\n";
    for (extra, expected) in [("", 1), ("  const broken: ;\n", 2)] {
        project.write("vendors.d.ts", &format!("{source}{extra}}}\n"));
        let (status, report) = project.report(&["vendors.d.ts"], "");
        assert_eq!(status, Some(expected), "{report}");
        assert_eq!(
            cited(&report),
            [("vendors.d.ts".to_owned(), "—".to_owned())]
        );
    }
}

#[test]
fn adapters_supply_prose_to_built_in_rules() {
    let project = Project::adapted(
        &json!(["prose"]),
        &json!({"omnicaliber/no-em-dash": {"severity": "error"}, "omnicaliber/heading-increment": {}}),
    );
    let source = "meta — ignored\ntext: é — b\n";
    project.write("a.notes", source);
    project.write("b.md", "a — b\n");

    // A directory includes the configured extension.
    let (status, report) = project.report(&["."], "");
    assert_eq!(status, Some(1), "{report}");
    assert!(project.ran());
    let paths: Vec<_> = cited(&report).into_iter().map(|(path, _)| path).collect();
    assert_eq!(paths, ["a.notes", "b.md"]);
    let finding = &report["artifacts"][0]["findings"][0];
    let start = source.rfind('\u{2014}').unwrap();
    assert_eq!(finding["fragments"][0]["span"]["start"], start, "{finding}");

    let (_, report) = project.report(&["--format", "notes", "-"], source);
    assert_eq!(cited(&report).len(), 1, "{report}");
    let (status, _, error) = project.run(&["--format", "nots", "-"], source);
    assert_eq!(status, Some(2));
    assert!(error.contains("unknown format \"nots\""), "{error}");
}

#[test]
fn comment_adapters_replace_the_bundled_reader() {
    let project = Project::adapted(
        &json!(["prose", "omnicaliber/code-comments@1"]),
        &json!({"omnicaliber/no-em-dash": {"severity": "error"}}),
    );
    project.adapt_python();
    project.write("a.py", "# one — two\ntext: three — four\n");
    let (_, report) = project.report(&["a.py"], "");
    assert!(project.ran());
    assert_eq!(cited(&report).len(), 1, "{report}");
    assert!(
        report["artifacts"][0]["findings"][0]["fragments"][0]["span"]["start"].as_u64() > Some(12)
    );
}

#[test]
fn linked_rules_read_directives_from_the_configured_comment_adapter() {
    let project = Project::adapted(
        &json!(["prose", "omnicaliber/code-comments@1"]),
        &json!({"omnicaliber/todo-date": {"options":{"today":"2026-12-10"}}, "omnicaliber/unused-suppression": {}}),
    );
    project.adapt_python();
    let todo = "# TODO(2020-01-01): old";
    project.write("a.py", todo);
    let (_, before) = project.report(&["a.py"], "");
    assert_eq!(cited(&before).len(), 1, "{before}");
    for directive in [
        "omnicaliber-disable-next-line",
        "<!-- omnicaliber-disable-next-line -->",
    ] {
        project.write("a.py", &format!("text: {directive}\n{todo}\n"));
        let (status, report) = project.report(&["a.py"], "");
        assert_eq!(status, Some(0), "{report}");
        assert!(cited(&report).is_empty(), "{report}");
    }
}

#[test]
fn a_partial_adapter_result_keeps_visible_todos_and_the_extraction_error() {
    let project = Project::adapted(
        &json!(["prose", "omnicaliber/code-comments@1"]),
        &json!({"omnicaliber/todo-date": {"options":{"today":"2026-12-10"}}}),
    );
    project.adapt_python();
    project.write(
        "adapter.py",
        &common::worker(
            "notes",
            &ADAPTER.replace(
                r#"result["errors"] = []"#,
                r#"result["errors"] = ["partial extraction"]"#,
            ),
        ),
    );
    project.write(
        "a.py",
        "# TODO(2020-01-01): visible\ntext: omnicaliber-disable\n# TODO(2020-01-01): hidden\n",
    );
    let (status, report) = project.report(&["a.py"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(cited(&report).len(), 1, "{report}");
    assert!(
        report["artifacts"][0]["failures"]
            .to_string()
            .contains("partial extraction"),
        "{report}"
    );
}

#[test]
fn adapter_failures_fail_the_rules_that_read_the_file() {
    let project = Project::adapted(
        &json!(["prose"]),
        &json!({"omnicaliber/no-em-dash": {"severity": "error"}}),
    );
    project.write("a.notes", "text: fail — b\n");
    project.write("b.md", "a — b\n");
    let (status, report) = project.report(&["a.notes", "b.md"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(cited(&report).len(), 1, "{report}");
    let failure = report["artifacts"][0]["failures"].to_string();
    assert!(
        failure.contains("formats.notes: ") && failure.contains("omnicaliber/no-em-dash"),
        "{report}"
    );
}

#[test]
fn adapters_start_only_for_a_rule_that_reads_them() {
    let project = Project::adapted(
        &json!(["prose"]),
        &json!({"omnicaliber/unused-suppression": {}, "omnicaliber/heading-increment": {}}),
    );
    project.write("a.notes", "text: a\n");
    let (status, report) = project.report(&["a.notes"], "");
    assert_eq!(status, Some(0), "{report}");
    assert!(!project.ran());
}

#[test]
fn accepted_findings_need_review_after_the_adapter_changes() {
    let project = Project::adapted(
        &json!(["prose"]),
        &json!({"omnicaliber/no-em-dash": {"severity": "error"}}),
    );
    project.write("a.notes", "text: a — b\n");
    project.write("b.md", "a — b\n");
    let inputs = ["a.notes", "b.md"];
    let (status, _, error) = project.run(
        &[&["--write-baseline", "base.json"], &inputs[..]].concat(),
        "",
    );
    assert_eq!(status, Some(0), "{error}");
    let matched = [&["--baseline", "base.json"], &inputs[..]].concat();
    let (status, report) = project.report(&matched, "");
    assert_eq!(status, Some(0), "{report}");

    project.write(
        "adapter.py",
        &common::worker("notes", &format!("{ADAPTER}# changed\n")),
    );
    let (status, output, error) = project.run(&matched, "");
    assert_eq!(status, Some(1), "{error}");
    assert!(
        output.contains("a.notes") && !output.contains("b.md"),
        "{output}"
    );
}

/// Each source has one em dash that a Markdown parser skips.
const UNKNOWN: [(&str, &str); 3] = [
    ("a.tex", "Intro.\n\n    indented \u{2014} line\n"),
    (
        "b.rst",
        "Intro.\n\n.. versionadded:: 1.0\n\n    body \u{2014} text\n",
    ),
    ("c.mkdn", "Intro.\n\n    indented \u{2014} line\n"),
];

fn em_dash_project() -> Project {
    Project::new(&json!({"rules": {"omnicaliber/no-em-dash": {"severity": "error"}}}))
}

#[test]
fn unknown_extensions_fail_and_other_files_still_report() {
    let project = em_dash_project();
    for (path, source) in UNKNOWN {
        project.write(path, source);
    }
    project.write("README", "a\n");
    project.write("d.md", "a \u{2014} b\n");
    let (status, report) = project.report(&["a.tex", "b.rst", "c.mkdn", "README", "d.md"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(report["gate"], "error");
    assert_eq!(report["completion"], "partial");
    assert_eq!(cited(&report), [("d.md".to_owned(), "\u{2014}".to_owned())]);
    let artifacts = report["artifacts"].as_array().unwrap();
    for (path, message) in [
        ("a.tex", "`.tex`"),
        ("b.rst", "`.rst`"),
        ("c.mkdn", "`.mkdn`"),
        ("README", "no file extension"),
    ] {
        let artifact = artifacts
            .iter()
            .find(|artifact| artifact["path"] == path)
            .unwrap();
        let failure = artifact["failures"][0]["message"].as_str().unwrap();
        assert!(failure.contains(message), "{failure}");
    }

    // Fixing reports the same failure and still fixes the other files.
    let (status, _, error) = project.run(&["--fix", "a.tex", "d.md"], "");
    assert_eq!(status, Some(2), "{error}");
    assert!(error.contains("unknown file extension `.tex`"), "{error}");

    // A rule that skips one file doesn't hide the other file's failure.
    project.write("e.toml", "key = 1\n");
    let rule = ["--rule", "omnicaliber/no-em-dash", "e.toml", "a.tex"];
    let (status, _, error) = project.run(&rule, "");
    assert_eq!(status, Some(2), "{error}");
    assert!(error.contains("unknown file extension `.tex`"), "{error}");

    // Describing the file takes the same option as checking it.
    let (status, _, error) = project.invoke(&["describe", "a.tex"], "");
    assert_eq!(status, Some(2), "{error}");
    let (status, output, error) =
        project.invoke(&["describe", "--format", "markdown", "a.tex"], "");
    assert_eq!(status, Some(0), "{error}");
    assert!(output.contains("omnicaliber/no-em-dash"), "{output}");

    // A misspelled name is a missing file, not a format problem.
    let (status, _, error) = project.run(&["dcos"], "");
    assert_eq!(status, Some(2));
    assert!(
        !error.contains("extension") && error.contains("dcos"),
        "{error}"
    );
}

#[test]
fn a_named_format_reads_any_extension() {
    let project = em_dash_project();
    for (path, source) in UNKNOWN {
        project.write(path, source);
        for (format, count) in [("markdown", 0), ("text", 1)] {
            let (status, report) = project.report(&["--format", format, path], "");
            assert_eq!(status, Some(count), "{path} as {format}: {report}");
            assert_eq!(report["completion"], "complete");
        }
    }
}

#[test]
fn plain_text_has_no_markdown_syntax() {
    let project = em_dash_project();
    let source = "# one \u{2014} two\r\n\r\n    `three \u{2014} four`\r\n";
    project.write("a.txt", source);
    let (status, report) = project.report(&["a.txt"], "");
    assert_eq!(status, Some(1), "{report}");
    let starts: Vec<_> = report["artifacts"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["fragments"][0]["span"]["start"].clone())
        .collect();
    let expected: Vec<_> = source
        .match_indices('\u{2014}')
        .map(|(at, _)| json!(at))
        .collect();
    assert_eq!(starts, expected, "{report}");
}

#[test]
fn toml_reports_the_rules_that_cannot_read_it() {
    let project = em_dash_project();
    project.write("a.toml", "# one \u{2014} two\nkey = 1\n");
    let (status, report) = project.report(&["a.toml"], "");
    assert_eq!(status, Some(0), "{report}");
    let skipped = report["artifacts"][0]["skipped"].to_string();
    assert!(skipped.contains("omnicaliber/no-em-dash"), "{report}");
}

const MDX: &str = "import { Tabs, Tab } from './tabs'\n\n<Note>inline \u{2014} note</Note>\n\n<Tabs>\n  <Tab title=\"prop \u{2014} text\">\n\n    nested \u{2014} tab\n\n  </Tab>\n</Tabs>\n";

#[test]
fn mdx_checks_text_in_nested_components() {
    let project = em_dash_project();
    fs::create_dir(project.path().join("docs")).unwrap();
    project.write("docs/page.mdx", MDX);
    // Discovery finds the file, so the directory is enough.
    let (status, report) = project.report(&["docs"], "");
    assert_eq!(status, Some(1), "{report}");
    let starts: Vec<_> = report["artifacts"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["fragments"][0]["span"]["start"].clone())
        .collect();
    let expected = ["\u{2014} note", "\u{2014} tab"].map(|text| json!(MDX.find(text).unwrap()));
    assert_eq!(starts, expected, "{report}");

    let (status, report) = project.report(&["--format", "mdx", "-"], MDX);
    assert_eq!(status, Some(1), "{report}");
}

#[test]
fn malformed_mdx_fails_its_own_file() {
    let project = em_dash_project();
    project.write("a.mdx", "One \u{2014} two\n\n<Tab>\n");
    project.write("b.mdx", "One \u{2014} two\n");
    let (status, report) = project.report(&["a.mdx", "b.mdx"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(
        cited(&report),
        [("b.mdx".to_owned(), "\u{2014}".to_owned())]
    );
    let (_, _, error) = project.run(&["a.mdx"], "");
    assert!(
        error.contains("invalid MDX at line 4") && error.contains("closing tag for `<Tab>`"),
        "{error}"
    );
}

#[test]
fn mdx_comments_suppress_findings_and_can_be_fixed() {
    let project = Project::new(&json!({"rules": {
        "omnicaliber/no-em-dash": {"severity": "error"},
        "omnicaliber/unused-suppression": {"severity": "error"},
    }}));
    let used = "{/* omnicaliber-disable-next-line omnicaliber/no-em-dash */}\none \u{2014} two\n";
    project.write("a.mdx", used);
    let (status, report) = project.report(&["a.mdx"], "");
    assert_eq!(status, Some(0), "{report}");

    project.write("b.mdx", "One two {/* omnicaliber-disable-line */}\n");
    let (status, _, error) = project.run(&["--fix", "b.mdx"], "");
    assert_eq!(status, Some(0), "{error}");
    let fixed = fs::read_to_string(project.path().join("b.mdx")).unwrap();
    assert_eq!(fixed, "One two\n");
}

#[test]
fn mdx_supports_heading_and_front_matter_rules() {
    let project = Project::new(&json!({"rules": {
        "omnicaliber/heading-increment": {"severity": "error"},
        "omnicaliber/front-matter-schema": {
            "severity": "error",
            "options": {"schema": {"required": ["title"]}},
        },
    }}));
    let source =
        "---\ndescription: Uses <Tab> and {braces\n---\n\n# One\n\n<Tab>\n  ### Three\n</Tab>\n";
    project.write("a.mdx", source);
    let (status, report) = project.report(&["a.mdx"], "");
    assert_eq!(status, Some(1), "{report}");
    let found = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(found.len(), 2, "{report}");
}

#[test]
fn line_limits_read_files_that_prose_rules_skip() {
    let project = Project::new(&json!({"rules": {
        "omnicaliber/max-lines": {"options": {"max": 1}},
        "omnicaliber/no-em-dash": {"enabled": false},
        "omnicaliber/unused-suppression": {"enabled": false},
    }}));
    project.write("a.jsonld", "{\n\"a\":\n");
    project.write("b.toml", "a = 1\nb = 2\n");
    project.write("c.txt", "One.\nTwo.\n");
    // A parse error fails the run, and the finding stays beside it.
    let (status, report) = project.report(&["a.jsonld", "b.toml", "c.txt"], "");
    assert_eq!(status, Some(2), "{report}");
    let expected = [
        ("a.jsonld", "\"a\":"),
        ("b.toml", "b = 2"),
        ("c.txt", "Two."),
    ];
    let expected = expected.map(|(path, text)| (path.to_owned(), text.to_owned()));
    assert_eq!(cited(&report), expected);
    assert_eq!(
        report["artifacts"][0]["failures"].as_array().unwrap().len(),
        1
    );

    for (format, source) in [("text", "One.\nTwo.\n"), ("toml", "a = 1\nb = 2\n")] {
        let (status, report) = project.report(&["--format", format, "-"], source);
        assert_eq!(status, Some(0), "{report}");
        assert_eq!(cited(&report).len(), 1, "{report}");
    }
}

#[test]
fn a_line_limit_starts_an_adapter_only_to_read_directives() {
    let rules = json!({"omnicaliber/max-lines": {"options": {"max": 2}}});
    let project = Project::adapted(&json!(["prose", "omnicaliber/code-comments@1"]), &rules);
    let directive = "text: omnicaliber-disable omnicaliber/max-lines\n";
    for (source, findings, started) in [
        ("One.\nTwo.\n", 0, false),
        ("One.\nTwo.\nThree.\n", 1, true),
        (&format!("{directive}Two.\nThree.\n"), 0, true),
    ] {
        project.write("a.notes", source);
        let (status, report) = project.report(&["--rule", "omnicaliber/max-lines", "a.notes"], "");
        assert_eq!(status, Some(0), "{report}");
        assert_eq!(cited(&report).len(), findings, "{report}");
        assert_eq!(project.ran(), started, "{source}");
    }

    // Without its directives, the finding stays and the run fails.
    project.write("a.notes", "fail\nTwo.\nThree.\n");
    let (status, report) = project.report(&["--rule", "omnicaliber/max-lines", "a.notes"], "");
    assert_eq!(status, Some(2), "{report}");
    assert_eq!(cited(&report).len(), 1, "{report}");
}

#[test]
fn code_block_and_mdx_comment_references_can_be_suppressed() {
    let project = Project::new(&json!({
        "project": "project.json",
        "rules": {
            "omnicaliber/references-exist": {},
            "omnicaliber/unused-suppression": {"severity": "error"},
        },
    }));
    project.write(
        "project.json",
        &json!({
            "projects": [{"name": "local", "root": ".", "revision": "test"}],
            "reference_types": [{
                "name": "script",
                "references": r"(?P<id>scripts/\w+\.sh)",
                "paths_from": "project",
                "code_blocks": true,
            }],
        })
        .to_string(),
    );
    let body = "```sh\nsh scripts/a.sh\n```\n\n";
    let rule = "omnicaliber/references-exist";
    for (path, open, close) in [("a.md", "<!--", "-->"), ("a.mdx", "{/*", "*/}")] {
        // MDX comments are references, and HTML comments aren't.
        let comment = format!("{open} scripts/b.sh {close}\n");
        let source = format!("{body}{comment}");
        project.write(path, &source);
        let (status, report) = project.report(&[path], "");
        assert_eq!(status, Some(1), "{report}");
        let found: Vec<_> = cited(&report).into_iter().map(|(_, text)| text).collect();
        let expected: &[_] = if path == "a.mdx" {
            &["scripts/a.sh", "scripts/b.sh"]
        } else {
            &["scripts/a.sh"]
        };
        assert_eq!(found, expected, "{path}");

        let region = format!(
            "{open} omnicaliber-disable {rule} {close}\n\n{source}\n{open} omnicaliber-enable {rule} {close}\n"
        );
        project.write(path, &region);
        let (status, report) = project.report(&[path], "");
        assert_eq!(status, Some(0), "{report}");
    }
    let module = format!(
        "{{/* omnicaliber-disable {rule} */}}\n\nexport const a = 1 // scripts/a.sh\n\n{{/* omnicaliber-enable {rule} */}}\n"
    );
    project.write("a.mdx", &module);
    let (status, report) = project.report(&["a.mdx"], "");
    assert_eq!(status, Some(0), "{report}");

    // A directive in the block itself leaves the finding in the report.
    let inside = format!("// omnicaliber-disable-next-line {rule}\n");
    project.write(
        "a.mdx",
        &format!("export const a = 1\n{inside}export const b = 1 // scripts/a.sh\n"),
    );
    let (status, report) = project.report(&["a.mdx"], "");
    assert_eq!(status, Some(1), "{report}");
}

#[test]
fn markdown_prose_is_independent_of_metadata_rules() {
    let dash = "omnicaliber/no-em-dash";
    for reader in [false, true] {
        let mut rules = json!({(dash): {"severity":"error"}});
        if reader {
            rules["omnicaliber/front-matter-truncated-value"] = json!({});
        }
        let project = Project::new(&json!({"rules": rules, "overrides": [{
            "files": ["a.md"], "rules": {}, "structured": {"front_matter_fields":["SUMMARY", "Title", "Title"]}
        }]}));
        let source =
            "---\r\nTitle: Café — title\r\nSUMMARY: 'a — b'\r\n---\r\n\r\nBody — here.\r\n";
        project.write("body.md", source);
        let (status, body) = project.report(&["body.md"], "");
        assert_eq!(status, Some(1), "{body}");
        let found = body["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(found.len(), 1, "{body}");
        assert_eq!(found[0]["fragments"][0]["line"], 6);
        project.write("a.md", source);
        let scan = || project.report(&["--rule-coverage", "a.md"], "");
        let (status, report) = scan();
        assert_eq!(status, Some(1), "{report}");
        assert_eq!(report["rule_coverage"][dash]["status"], "checked");
        let spans: Vec<_> = report["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["fragments"][0]["span"].clone())
            .collect();
        let expected: Vec<_> = source
            .match_indices('—')
            .map(|(at, text)| json!({"start":at, "end":at+text.len()}))
            .collect();
        assert_eq!(spans, expected, "{report}");

        for broken in ["---\ntitle: [\n---\nBody", "---\nsummary: unfinished"] {
            project.write("a.md", broken);
            let (status, report) = scan();
            assert_eq!(status, Some(2), "{report}");
            assert_eq!(
                report["rule_coverage"][dash]["status"], "incomplete",
                "{report}"
            );
            let failures = report["artifacts"][0]["failures"].as_array().unwrap();
            assert_eq!(failures.len(), 1, "{report}");
            assert!(
                failures[0]
                    .to_string()
                    .contains("invalid front matter at line"),
                "{report}"
            );
        }
    }
}

#[test]
fn selected_collections_are_unread_and_other_prose_still_reports() {
    let project = Project::new(&json!({
        "rules":{"omnicaliber/no-em-dash":{"severity":"error"}},
        "structured":{"front_matter_fields":["title", "missing", "description"]}
    }));
    project.write(
        "a.md",
        "---\ntitle: [one, two]\ndescription: foo — bar\n---\nBody — text",
    );
    let (status, report) = project.report(&["a.md"], "");
    assert_eq!(status, Some(1), "{report}");
    assert_eq!(cited(&report).len(), 2);
    let unread = report["artifacts"][0]["unread"].as_array().unwrap();
    assert_eq!(unread.len(), 1, "{report}");
    assert_eq!(unread[0]["line"], 2);
    assert!(unread[0]["reason"].as_str().unwrap().contains("title"));
}

#[test]
fn selecting_more_prose_preserves_local_findings_and_limits_baseline_edits() {
    let dash = "omnicaliber/no-em-dash";
    let rules = json!({(dash): {"severity":"error"}});
    let project = Project::new(&json!({"rules":rules}));
    let source = "---\nTitle: A — title\nSummary: Short\n---\n\nFirst — line\n\nLast — line\n";
    project.write("a.md", source);
    let record = || {
        let output = project.run(&["--write-baseline", "base.json", "a.md"], "");
        assert_eq!(output.0, Some(0), "{output:?}");
        let file: Value =
            serde_json::from_slice(&fs::read(project.path().join("base.json")).unwrap()).unwrap();
        file["entries"]["a.md"]["revision"]["occurrences"]
            .as_array()
            .unwrap()
            .clone()
    };
    let original = record();
    assert_eq!(original.len(), 2);
    project.write(
        "omnicaliber.json",
        &common::only(json!({"rules":rules,
        "structured":{"front_matter_fields":["Title","Summary"]}}))
        .to_string(),
    );
    let check = || {
        let (status, report) = project.report(&["--baseline", "base.json", "a.md"], "");
        assert_eq!(status, Some(1), "{report}");
        report["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["fragments"][0]["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(check(), [2]);
    let expanded = record();
    assert_eq!(original, expanded[1..]);
    project.write("a.md", &source.replace("First", "A changed first"));
    assert_eq!(check(), [6]);
    let changed = record();
    assert_eq!(expanded[0], changed[0]);
    assert_eq!(expanded[2], changed[2]);
    project.write("a.md", &source.replace("First — line", ""));
    assert_eq!(record(), [changed[0].clone(), changed[2].clone()]);
}
