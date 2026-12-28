//! Worker rules that read a file's path and source, report the whole file, and
//! share processes (ADR 0062).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Command, Stdio},
};

struct Project(tempfile::TempDir);

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn artifacts(&self) -> Vec<Value> {
        let report: Value = serde_json::from_str(&self.stdout)
            .unwrap_or_else(|_| panic!("{}\n{}", self.stdout, self.stderr));
        report["artifacts"].as_array().unwrap().clone()
    }
    /// Each finding as `path: rule: message`.
    fn findings(&self) -> Vec<String> {
        self.list("findings", |finding| {
            format!(
                "{}: {}",
                finding["rule_id"].as_str().unwrap(),
                finding["message"].as_str().unwrap()
            )
        })
    }
    /// Each failure as `path: rule: message`.
    fn failures(&self) -> Vec<String> {
        self.list("failures", |failure| {
            format!(
                "{}: {}",
                failure["extension"].as_str().unwrap(),
                failure["message"].as_str().unwrap()
            )
        })
    }
    fn list(&self, key: &str, text: impl Fn(&Value) -> String) -> Vec<String> {
        self.artifacts()
            .iter()
            .flat_map(|artifact| {
                let path = artifact["path"].as_str().unwrap();
                artifact[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| format!("{path}: {}", text(item)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

impl Project {
    /// A project with these rules, each with what it requires. `body` runs for
    /// each rule of each request.
    fn new(rules: &[(&str, &[&str])], body: &str) -> Self {
        Self::with_worker(rules, &common::worker("team", body))
    }

    fn with_worker(rules: &[(&str, &[&str])], worker: &str) -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        let options = json!({"type": "object"});
        let exports: serde_json::Map<_, _> = rules
            .iter()
            .map(|(name, requires)| {
                let rule = json!({"requires": requires, "options_schema": options});
                ((*name).to_owned(), rule)
            })
            .collect();
        let selected: serde_json::Map<_, _> = rules
            .iter()
            .map(|(name, _)| (format!("team/{name}"), json!({})))
            .collect();
        project.write(
            "team.json",
            &json!({
                "protocol": 2, "id": "team", "version": "1.0.0",
                "command": ["python3", "./worker.py"], "rules": exports,
            })
            .to_string(),
        );
        project.configure(&json!({"rules": selected}));
        project.write("worker.py", worker);
        project
    }

    fn configure(&self, config: &Value) {
        let mut config = config.clone();
        if config["plugins"].is_null() {
            config["plugins"] = json!([{"manifest": "team.json", "version": "1.0.0"}]);
        }
        self.write("omnicaliber.json", &common::only(config).to_string());
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.path().join(path)).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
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

/// Reports the process that checked each file.
const REPORT_PROCESS: &str = "
import os
result = {'findings': [{'location': {'kind': 'file'}, 'message': str(os.getpid())}]}
";

#[test]
fn a_rule_checks_a_name_against_its_directory() {
    let project = Project::new(
        &[("skill-name", &["source"])],
        "
import re
name = re.search(r'^name: (.+)$', r['source'], re.M)
folder = pathlib.PurePosixPath(r['path']).parent.name
found = []
if name[1] != folder:
    start, end = (len(r['source'][:at].encode()) for at in name.span(1))
    at = {'kind': 'source', 'span': {'start': start, 'end': end}}
    found = [{'location': at, 'message': f'expected {folder}'}]
result = {'findings': found}
",
    );
    project.write("skills/review/SKILL.md", "---\nname: review\n---\nText\n");
    project.write("skills/café/SKILL.md", "---\nname: cafe\n---\nText\n");
    let files = ["skills/review/SKILL.md", "skills/café/SKILL.md"];
    let run = project.run(&files);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stdout
            .contains("skills/café/SKILL.md:2:7: error: team/skill-name: expected café"),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("review/SKILL.md"), "{}", run.stdout);

    // The path is relative to the configuration, wherever the command runs.
    let mut command = project.command(&["--config", "../omnicaliber.json", "review/SKILL.md"]);
    command.current_dir(project.0.path().join("skills"));
    let nested = finish(command);
    assert_eq!(nested.code, Some(0), "{}{}", nested.stdout, nested.stderr);
}

#[test]
fn a_rule_reports_an_empty_file() {
    let body = "
found = [] if r['source'] else [{'location': {'kind': 'file'}, 'message': 'empty file'}]
result = {'findings': found}
";
    let project = Project::new(&[("not-empty", &["source"])], body);
    project.write("full.md", "Text\n");
    for empty in ["empty.md", "empty.txt", "empty.rs"] {
        project.write(empty, "");
        let run = project.run(&[empty, "full.md"]);
        assert_eq!(run.code, Some(1), "{}", run.stderr);
        let expected = format!("{empty}:1:1: error: team/not-empty: empty file");
        assert!(run.stdout.contains(&expected), "{}", run.stdout);
        assert!(!run.stdout.contains("full.md:"), "{}", run.stdout);
    }
    let run = project.json(&["empty.md"]);
    let fragment = &run.artifacts()[0]["findings"][0]["fragments"][0];
    assert_eq!(
        fragment["span"],
        json!({"start": 0, "end": 0}),
        "{fragment}"
    );
    assert_eq!(fragment["excerpt"], "");
}

#[test]
fn a_rule_reports_a_path_in_a_code_block_at_its_line() {
    let body = "
import re
found = []
for match in re.finditer(r'^cat (.+)$', r['source'], re.M):
    if not (pathlib.Path(r['root']) / match[1]).exists():
        start, end = (len(r['source'][:at].encode()) for at in match.span(1))
        at = {'kind': 'source', 'span': {'start': start, 'end': end}}
        found.append({'location': at, 'message': 'missing file'})
result = {'findings': found}
";
    let project = Project::new(&[("paths", &["source"])], body);
    project.write("present.txt", "");
    project.write(
        "guide.md",
        "# Café\n\n```sh\ncat present.txt\ncat missing.txt\n```\n",
    );
    let run = project.run(&["guide.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stdout
            .contains("guide.md:5:5: error: team/paths: missing file\n  \"missing.txt\""),
        "{}",
        run.stdout
    );
}

/// The second rule fails on `b.md`. The others report every file.
fn fails_on_b(failure: &str) -> String {
    format!(
        "
if r['export'] == 'second' and r['path'] == 'b.md':
    {failure}
result = {{'findings': [{{'location': {{'kind': 'file'}}, 'message': 'checked'}}]}}
"
    )
}

#[test]
fn a_failure_names_its_rule_and_file_and_keeps_every_other_finding() {
    for (failure, reason) in [
        ("sys.exit('worker broke')", "worker broke"),
        ("time.sleep(60)", "timed out"),
        ("print('not a response', flush=True); time.sleep(60)", ""),
    ] {
        let rules: [(&str, &[&str]); 3] = [
            ("first", &["prose"]),
            ("second", &["prose"]),
            ("third", &["prose"]),
        ];
        let project = Project::new(&rules, &fails_on_b(failure));
        project.configure(&json!({
            "plugins": [{"manifest": "team.json", "version": "1.0.0", "timeout_seconds": 5}],
            "rules": {"team/first": {}, "team/second": {}, "team/third": {}},
        }));
        for file in ["a.md", "b.md", "c.md"] {
            project.write(file, "Text\n");
        }
        let run = project.json(&["--jobs", "1", "a.md", "b.md", "c.md"]);
        assert_eq!(run.code, Some(2), "{failure}: {}", run.stderr);
        let expected: Vec<_> = ["a.md", "b.md", "c.md"]
            .iter()
            .flat_map(|file| ["first", "second", "third"].map(|rule| (file, rule)))
            .filter(|(file, rule)| (**file, *rule) != ("b.md", "second"))
            .map(|(file, rule)| format!("{file}: team/{rule}: checked"))
            .collect();
        assert_eq!(run.findings(), expected, "{failure}: {}", run.stderr);
        let failures = run.failures();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with("b.md: team/second: "),
            "{failures:?}"
        );
        assert!(failures[0].contains(reason), "{failures:?}");
    }
}

/// A message that imitates another finding and changes the terminal's color.
const SPOOF: &str = "bad\r\nx.md:9:9: error: fake/rule: \u{1b}[31mred \u{202e}\u{9b}0m \u{fc}ber \u{1f469}\u{200d}\u{1f4bb}";

#[test]
fn text_escapes_a_message_and_json_keeps_it() {
    // A whole-file finding has no excerpt, so each finding prints one line.
    let body = format!(
        "result = {{'findings': [{{'location': {{'kind': 'file'}}, 'message': json.loads(r'''{}''')}}]}}",
        json!(SPOOF)
    );
    let project = Project::new(&[("one", &["prose"])], &body);
    project.write("x.md", "hello\n");
    let text = project.run(&["x.md"]);
    assert_eq!(text.code, Some(1), "{}{}", text.stdout, text.stderr);
    let escaped = r"team/one: bad\r\nx.md:9:9: error: fake/rule: \u{1b}[31mred \u{202e}\u{9b}0m";
    let line = format!("{escaped} \u{fc}ber \u{1f469}\u{200d}\u{1f4bb}");
    assert_eq!(text.stdout.lines().count(), 1, "{}", text.stdout);
    assert!(text.stdout.trim_end().ends_with(&line), "{}", text.stdout);

    let json = project.json(&["x.md"]);
    assert_eq!(json.findings(), [format!("x.md: team/one: {SPOOF}")]);
}

// Windows doesn't allow these characters in a file name.
#[cfg(unix)]
#[test]
fn text_escapes_a_file_name() {
    let body = "
if 'fails' in r['path']:
    sys.exit('stopped')
result = {'findings': [{'location': {'kind': 'file'}, 'message': 'checked'}]}
";
    let project = Project::new(&[("one", &["prose"])], body);
    let names = [
        "a\ny.md:9:9: error: \u{1b}[31m.md",
        "fails\ny.md:9:9: error: .md",
    ];
    for name in names {
        project.write(name, "hello\n");
    }
    for option in ["--quiet", "--verbose"] {
        let run = project.run(&[option, names[0], names[1]]);
        assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
        for text in [&run.stdout, &run.stderr] {
            assert!(!text.contains('\u{1b}'), "{text}");
            assert!(!text.lines().any(|line| line.starts_with("y.md")), "{text}");
        }
    }
    let run = project.run(&[names[0]]);
    let expected = r"a\ny.md:9:9: error: \u{1b}[31m.md:1:1: error: team/one: checked";
    assert_eq!(run.stdout.lines().next(), Some(expected), "{}", run.stdout);
}

#[test]
fn a_failure_labels_standard_error_as_the_workers() {
    let worker = r#"
import json, sys
for line in sys.stdin:
    for check in json.loads(line)["checks"]:
        if check["export"] == "one":
            print("debug!", flush=True)
        else:
            sys.exit("boom\nx.md:9:9: error: fake/rule: \x1b[31mred")
"#;
    let project = Project::with_worker(&[("one", &["prose"]), ("two", &["prose"])], worker);
    project.write("x.md", "hello\n");
    let json = project.json(&["x.md"]);
    let failures = json.failures();
    assert_eq!(failures.len(), 2, "{failures:?}");
    for failure in &failures {
        assert!(
            failure.contains("; worker's standard error: boom\nx.md:9:9: error"),
            "{failure}"
        );
    }
    // Standard error holds the failures, with each continuation line indented.
    assert_eq!(json.code, Some(2));
    assert!(
        json.stderr
            .contains("boom\n  x.md:9:9: error: fake/rule: \\u{1b}[31mred"),
        "{}",
        json.stderr
    );
    assert!(!json.stderr.contains('\u{1b}'), "{}", json.stderr);
}

/// The parts of `MessagePack` that a small worker needs, from the standard
/// library, because the Python that runs these tests may have no packages.
const MSGPACK: &str = "
import struct, sys
def number(form):
    return struct.unpack('>' + form, take(struct.calcsize('>' + form)))[0]
def take(size):
    global at
    at += size
    return data[at - size:at]
def load():
    tag = take(1)[0]
    if tag < 0x80: return tag
    if tag < 0x90: return {load(): load() for _ in range(tag & 15)}
    if tag < 0xa0: return [load() for _ in range(tag & 15)]
    if tag < 0xc0: return take(tag & 31).decode()
    if tag == 0xc0: return None
    if tag in (0xc2, 0xc3): return tag == 0xc3
    if tag == 0xcb: return number('d')
    if tag in (0xcc, 0xcd, 0xce): return number('BHI'[tag - 0xcc])
    if tag in (0xd9, 0xda, 0xdb): return take(number('BHI'[tag - 0xd9])).decode()
    raise ValueError(hex(tag))
def dump(value):
    if isinstance(value, dict):
        return bytes([0x80 + len(value)]) + b''.join(dump(k) + dump(v) for k, v in value.items())
    if isinstance(value, list):
        return bytes([0x90 + len(value)]) + b''.join(map(dump, value))
    if isinstance(value, int):
        return b'\\xce' + struct.pack('>I', value)
    return b'\\xda' + struct.pack('>H', len(value.encode())) + value.encode()
while prefix := sys.stdin.buffer.read(4):
    data, at = sys.stdin.buffer.read(int.from_bytes(prefix, 'big')), 0
    message = load()
    for check in message['checks']:
        BODY
        answer = {'protocol': 2, 'request': message['request'], 'export': check['export'],
                  'id': 'team', 'version': '1.0.0', 'result': {'findings': findings}}
        answer = dump(answer)
        sys.stdout.buffer.write(len(answer).to_bytes(4, 'big') + answer)
        sys.stdout.buffer.flush()
";

/// A project whose manifest selects an encoding.
fn encoded(encoding: &str, rules: &[(&str, &[&str])], worker: &str) -> Project {
    let project = Project::with_worker(rules, worker);
    let path = project.0.path().join("team.json");
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["encoding"] = json!(encoding);
    project.write("team.json", &manifest.to_string());
    project
}

#[test]
fn a_plugin_can_exchange_messagepack() {
    let body = "if check['export'] == 'breaks' and message['path'] == 'a.md': sys.exit('broken')
        start = message['source'].encode().index(b'TODO')
        findings = [{'location': {'kind': 'source', 'span': {'start': start, 'end': start + 4}},
                     'message': check['export']}]";
    let project = encoded(
        "msgpack",
        &[("breaks", &["source"]), ("works", &["source"])],
        &MSGPACK.replace("BODY", body),
    );
    project.write("a.md", "Café\u{2028} TODO\n");
    project.write("b.md", &format!("{}TODO\n", "words ".repeat(50_000)));
    let run = project.json(&["--jobs", "1", "a.md", "b.md"]);
    assert_eq!(
        run.findings(),
        [
            "a.md: team/works: works",
            "b.md: team/breaks: breaks",
            "b.md: team/works: works"
        ],
        "{}",
        run.stderr
    );
    let failures = run.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("a.md: team/breaks") && failures[0].contains("broken"),
        "{failures:?}"
    );
}

#[test]
fn a_worker_must_write_the_format_that_its_manifest_names() {
    let rules: &[(&str, &[&str])] = &[("rule", &["prose"])];
    let json_worker = "print('{\"protocol\": 2}', flush=True)\nimport time\ntime.sleep(30)\n";
    let project = encoded("msgpack", rules, json_worker);
    project.write("a.md", "Text\n");
    let failures = project.json(&["a.md"]).failures();
    assert!(
        failures[0].contains("aren't a MessagePack response") && failures[0].contains("protocol"),
        "{failures:?}"
    );
    let run = encoded("cbor", rules, json_worker).run(&["a.md"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("expected `json` or `msgpack`"),
        "{}",
        run.stderr
    );
}

#[test]
fn rules_and_files_share_a_process() {
    let project = Project::new(
        &[
            ("one", &["prose"]),
            ("two", &["prose"]),
            ("three", &["source"]),
        ],
        REPORT_PROCESS,
    );
    for file in ["a.md", "b.md", "c.md"] {
        project.write(file, "Text\n");
    }
    let run = project.json(&["--jobs", "1", "a.md", "b.md", "c.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let findings = run.findings();
    assert_eq!(findings.len(), 9);
    let processes: BTreeSet<_> = findings
        .iter()
        .map(|finding| finding.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(processes.len(), 1, "{findings:?}");
}

#[test]
fn a_worker_that_stops_after_each_request_still_checks_every_file() {
    let worker = format!("{}    break\n", common::worker("team", REPORT_PROCESS));
    let project = Project::with_worker(&[("rule", &["prose"])], &worker);
    for file in ["a.md", "b.md", "c.md"] {
        project.write(file, "Text\n");
    }
    let run = project.json(&["--jobs", "1", "a.md", "b.md", "c.md"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let processes: BTreeSet<_> = run.findings().into_iter().collect();
    assert_eq!(processes.len(), 3, "{processes:?}");
}

#[test]
fn output_that_arrives_late_does_not_fail_the_next_file() {
    // The next request shows that the host accepted the last answer, so the log
    // can't arrive early enough to count as part of that answer.
    let worker = common::worker("team", REPORT_PROCESS).replace(
        "for line in sys.stdin:\n",
        "for index, line in enumerate(sys.stdin):
    if index: print('a late log', flush=True)\n",
    );
    let project = Project::with_worker(&[("rule", &["prose"])], &worker);
    for file in ["a.md", "b.md", "c.md"] {
        project.write(file, "Text\n");
    }
    let run = project.json(&["--jobs", "1", "a.md", "b.md", "c.md"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert!(run.failures().is_empty(), "{:?}", run.failures());
    // Another process answers for each one that logged.
    let processes: BTreeSet<_> = run
        .findings()
        .iter()
        .map(|finding| finding.rsplit(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(processes.len(), 3, "{processes:?}");
}

#[test]
fn an_answer_to_another_request_is_a_failure() {
    for (field, value) in [
        ("request", "r['request'] - 1"),
        ("export", "'other'"),
        ("protocol", "1"),
        ("id", "'other'"),
    ] {
        let worker = common::worker("team", "result = {'findings': []}").replace(
            "print(",
            &format!("response['{field}'] = {value}\n        print("),
        );
        let project = Project::with_worker(&[("rule", &["prose"])], &worker);
        project.write("a.md", "Text\n");
        let run = project.json(&["a.md"]);
        assert_eq!(run.code, Some(2), "{field}: {}", run.stdout);
        assert_eq!(run.failures().len(), 1, "{field}: {}", run.stdout);
    }
}

#[test]
fn a_location_must_fit_what_the_rule_requires() {
    let span = json!({"start": 0, "end": 1});
    for (requires, finding) in [
        (
            "prose",
            json!({"location": {"kind": "source", "span": span}}),
        ),
        (
            "source",
            json!({"location": {"kind": "prose", "span": span}}),
        ),
        // An empty span, a split character, and one that runs past the end.
        (
            "source",
            json!({"location": {"kind": "source", "span": {"start": 0, "end": 0}}}),
        ),
        (
            "source",
            json!({"location": {"kind": "source", "span": {"start": 0, "end": 4}}}),
        ),
        (
            "source",
            json!({"location": {"kind": "source", "span": {"start": 0, "end": 99}}}),
        ),
        ("source", json!({})),
        ("source", json!({"span": span})),
    ] {
        let mut finding = finding;
        finding["message"] = json!("found");
        let project = Project::new(
            &[("rule", &[requires])],
            &format!("result = {{'findings': [{finding}]}}"),
        );
        project.write("a.md", "Café\n");
        let run = project.json(&["a.md"]);
        assert_eq!(run.code, Some(2), "{finding}: {}", run.stdout);
        assert!(run.findings().is_empty(), "{finding}: {}", run.stdout);
        assert_eq!(run.failures().len(), 1, "{finding}");
    }
}

#[test]
fn a_whole_file_finding_can_be_accepted_or_suppressed() {
    let project = Project::new(&[("rule", &["source"])], REPORT_PROCESS);
    project.write(
        "worker.py",
        &common::worker(
            "team",
            "result = {'findings': [{'location': {'kind': 'file'}, 'message': 'no owner'}]}",
        ),
    );
    project.write("a.md", "Text\n");
    let written = project.run(&["--write-baseline", "accepted.json", "a.md"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    let accepted = project.run(&["--baseline", "accepted.json", "a.md"]);
    assert_eq!(accepted.code, Some(0), "{}", accepted.stdout);

    let directive = "<!-- omnicaliber-disable-line team/rule -->\n";
    project.write("first.md", &format!("{directive}\nText\n"));
    assert_eq!(project.run(&["first.md"]).code, Some(0));
    project.write("later.md", &format!("Text\n\n{directive}"));
    assert_eq!(project.run(&["later.md"]).code, Some(1));
}

#[test]
fn a_baseline_tells_whole_file_findings_apart_by_message() {
    let project = Project::new(
        &[("rule", &["source"])],
        "
found = [{'location': {'kind': 'file'}, 'message': 'no ' + name}
         for name in ('owner', 'license', 'title') if name not in r['source']]
result = {'findings': found}
",
    );
    project.write("a.md", "The title\n");
    let written = project.run(&["--write-baseline", "accepted.json", "a.md"]);
    assert_eq!(written.code, Some(0), "{}", written.stderr);
    for source in ["The title\n", "The title\n\nMore text\n"] {
        project.write("a.md", source);
        let accepted = project.run(&["--baseline", "accepted.json", "a.md"]);
        assert_eq!(accepted.code, Some(0), "{source:?}: {}", accepted.stdout);
    }
    project.write("a.md", "More text\n");
    let changed = project.run(&["--baseline", "accepted.json", "a.md"]);
    assert_eq!(changed.code, Some(1), "{}", changed.stderr);
    assert!(changed.stdout.contains("no title"), "{}", changed.stdout);
    assert!(!changed.stdout.contains("no owner"), "{}", changed.stdout);
}

#[test]
fn a_whole_file_finding_can_insert_text() {
    let project = Project::new(
        &[("final-newline", &["source"])],
        "
end = len(r['source'].encode())
edit = {'span': {'start': end, 'end': end}, 'replacement': '\\n'}
found = [{'location': {'kind': 'file'}, 'message': 'no final newline',
          'fix': {'safety': 'safe', 'edits': [edit]}}]
result = {'findings': [] if r['source'].endswith('\\n') else found}
",
    );
    project.write("a.md", "Café");
    let fixed = project.run(&["--fix", "a.md"]);
    assert_eq!(fixed.code, Some(0), "{}{}", fixed.stdout, fixed.stderr);
    assert_eq!(project.read("a.md"), "Café\n");
}

#[test]
fn standard_input_has_no_path() {
    let project = Project::new(
        &[("rule", &["source"])],
        "
message = f\"{r.get('path')} {r['source']}\"
result = {'findings': [{'location': {'kind': 'file'}, 'message': message}]}
",
    );
    let mut child = project
        .command(&["--output-format", "json", "--format", "md", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"typed").unwrap();
    let output = child.wait_with_output().unwrap();
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains("None typed"), "{report}");
}

#[test]
fn a_rule_gets_only_the_inputs_that_it_requires() {
    let project = Project::new(
        &[
            ("prose", &["prose"]),
            ("source", &["source"]),
            ("both", &["source", "prose"]),
            ("fields", &["front_matter"]),
            ("all", &["front_matter", "source", "prose"]),
        ],
        "
inputs = ' '.join(key for key in ('prose', 'source', 'front_matter') if key in r)
result = {'findings': [{'location': {'kind': 'file'}, 'message': inputs}]}
",
    );
    project.write("a.md", "Text\n");
    let mut findings = project.json(&["a.md"]).findings();
    findings.sort();
    assert_eq!(
        findings,
        [
            "a.md: team/all: prose source front_matter",
            "a.md: team/both: prose source",
            "a.md: team/fields: front_matter",
            "a.md: team/prose: prose",
            "a.md: team/source: source",
        ]
    );
}

/// Each field with its value and the source text of its key and value.
const FIELDS: &str = "import json, pathlib
data = pathlib.Path(message['root'], message['path']).read_bytes()
fields = message['front_matter']['fields']
def text(span): return data[span['start']:span['end']].decode() if span else None
found = [[at['pointer'], text(at.get('key')), text(at.get('value'))]
         for at in message['front_matter']['locations']]
findings = [{'location': {'kind': 'file'}, 'message': json.dumps([fields, found])}]";

#[test]
fn a_rule_gets_the_front_matter_in_both_encodings() {
    let json_body = format!("{FIELDS}\nresult = {{'findings': findings}}");
    let msgpack_body = FIELDS.replace('\n', "\n        ");
    for (encoding, worker) in [
        ("json", common::worker("team", &json_body)),
        ("msgpack", MSGPACK.replace("BODY", &msgpack_body)),
    ] {
        let project = encoded(encoding, &[("rule", &["front_matter"])], &worker);
        for (source, expected) in [
            ("Text\n", json!([null, []])),
            ("", json!([null, []])),
            ("---\n---\nText\n", json!([{}, []])),
            ("---\n# Only a comment\n---\n", json!([{}, []])),
            (
                // A byte order mark, CRLF, and source order that isn't alphabetical.
                "\u{feff}---\r\nzeta: 'Café'\r\nalpha: 2 # two\r\n---\r\nText\r\n",
                json!([
                    {"zeta": "Café", "alpha": 2},
                    [["/zeta", "zeta", "'Café'"], ["/alpha", "alpha", "2"]],
                ]),
            ),
            (
                "---\nflag: true\nratio: 1.5\ndate: 2026-12-13\nnone: null\nempty:\ntags: [a, {b/c~d: e}]\n---\n",
                json!([
                    {
                        "flag": true, "ratio": 1.5, "date": "2026-12-13", "none": null,
                        "empty": null, "tags": ["a", {"b/c~d": "e"}],
                    },
                    [
                        ["/flag", "flag", "true"],
                        ["/ratio", "ratio", "1.5"],
                        ["/date", "date", "2026-12-13"],
                        ["/none", "none", "null"],
                        ["/empty", "empty", null],
                        ["/tags", "tags", null],
                        ["/tags/0", null, "a"],
                        ["/tags/1", null, null],
                        ["/tags/1/b~1c~0d", "b/c~d", "e"],
                    ],
                ]),
            ),
            (
                // Each span ends with its text, not at the next token.
                "---\nq: \"a \\\" b\"  # two\ns: 'it''s' # c\nt: !!str '5' \nf: {\"k\" : 'v' , i: }\n---\n",
                json!([
                    {"q": "a \" b", "s": "it's", "t": "5", "f": {"k": "v", "i": null}},
                    [
                        ["/q", "q", "\"a \\\" b\""],
                        ["/s", "s", "'it''s'"],
                        ["/t", "t", "!!str '5'"],
                        ["/f", "f", null],
                        ["/f/k", "\"k\"", "'v'"],
                        ["/f/i", "i", null],
                    ],
                ]),
            ),
            (
                // An alias has its own location, and its contents have the anchor's.
                "---\na: &x {k: v}\nb: *x\nc: &y hi\nd: *y\n---\n",
                json!([
                    {"a": {"k": "v"}, "b": {"k": "v"}, "c": "hi", "d": "hi"},
                    [
                        ["/a", "a", null],
                        ["/a/k", "k", "v"],
                        ["/b", "b", null],
                        ["/b/k", "k", "v"],
                        ["/c", "c", "&y hi"],
                        ["/d", "d", "*y"],
                    ],
                ]),
            ),
        ] {
            project.write("a.mdx", source);
            let run = project.json(&["a.mdx"]);
            let findings = run.findings();
            assert_eq!(
                findings.len(),
                1,
                "{source:?}: {}{}",
                run.stdout,
                run.stderr
            );
            let message = findings[0].strip_prefix("a.mdx: team/rule: ").unwrap();
            let found: Value = serde_json::from_str(message).unwrap();
            assert_eq!(found, expected, "{encoding}: {source:?}");
        }
    }
}

#[test]
fn unreadable_front_matter_fails_only_the_rules_that_require_it() {
    let project = Project::new(
        &[("fields", &["front_matter"]), ("text", &["source"])],
        "result = {'findings': [{'location': {'kind': 'file'}, 'message': 'ran'}]}",
    );
    for (source, subject, reason) in [
        ("---\nname: [a\n---\n", "input", "at line 3, column 1"),
        ("---\nname: a\nname: b\n---\n", "input", "duplicated key"),
        ("---\n- a\n---\n", "input", "single YAML mapping"),
        ("---\n1: a\n---\n", "input", "keys must be strings"),
        ("---\nname: a\n", "input", "unterminated"),
        // YAML allows these values, but a request can't hold them.
        (
            "---\na:\n  - .inf\n---\n",
            "team/fields",
            "front matter field /a/0",
        ),
        (
            "---\na: .nan\n---\n",
            "team/fields",
            "front matter field /a",
        ),
        (
            "---\na: 12345678901234567890\n---\n",
            "team/fields",
            "64 bits",
        ),
    ] {
        project.write("a.md", source);
        let run = project.json(&["a.md"]);
        assert_eq!(run.code, Some(2), "{source:?}");
        assert_eq!(run.findings(), ["a.md: team/text: ran"], "{source:?}");
        let failures = run.failures();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with(&format!("a.md: {subject}: ")) && failures[0].contains(reason),
            "{failures:?}"
        );
        assert_eq!(run.artifacts()[0]["completed"], json!(["team/text"]));
    }
}

#[test]
fn malformed_front_matter_is_one_failure_for_every_rule() {
    let project = Project::new(
        &[("fields", &["front_matter"]), ("typed", &["source"])],
        "result = {'findings': []}",
    );
    let schema = json!({"options": {"schema": {"type": "object"}}});
    let typed = json!({"requires": "genre/guide@1"});
    for rules in [
        json!({"omnicaliber/front-matter-schema": schema}),
        json!({"team/fields": {}}),
        json!({"omnicaliber/front-matter-schema": schema, "team/fields": {}}),
        json!({"omnicaliber/front-matter-schema": schema, "team/fields": {}, "team/typed": typed}),
    ] {
        project.configure(&json!({
            "facets": {"genre": {"signals": [
                {"type": "genre/guide@1", "front_matter": ["guide"]},
            ]}},
            "rules": rules,
        }));
        for path in ["a.md", "a.mdx"] {
            project.write(path, "---\nname: 'é' b\n---\n\nText.\n");
            let run = project.json(&[path]);
            assert_eq!(run.code, Some(2), "{rules}: {}{}", run.stdout, run.stderr);
            let failures = run.failures();
            assert_eq!(failures.len(), 1, "{rules}: {failures:?}");
            assert!(
                failures[0]
                    .starts_with(&format!("{path}: input: invalid front matter at line 2, ")),
                "{failures:?}"
            );
            assert_eq!(run.artifacts()[0]["completed"], json!([]), "{rules}");
            let fix = project.run(&["--fix", path]);
            assert_eq!(fix.code, Some(2), "{rules}: {}", fix.stderr);
            let repeats = fix.stderr.matches("invalid front matter").count();
            assert_eq!(repeats, 1, "{rules}: {}", fix.stderr);
        }
    }
}

#[test]
fn a_front_matter_rule_reports_a_field_and_skips_other_formats() {
    let project = Project::new(
        &[("rule", &["front_matter"])],
        "
at = r['front_matter']['locations'][0]
result = {'findings': [{'location': {'kind': 'source', 'span': at['value']}, 'message': 'name'}]}
",
    );
    project.write("a.md", "---\nname: Café\n---\n");
    let run = project.run(&["a.md"]);
    assert!(
        run.stdout.contains("a.md:2:7: error: team/rule: name") && run.stdout.contains("Café"),
        "{}{}",
        run.stdout,
        run.stderr
    );
    for name in ["a.html", "a.yaml", "a.py"] {
        project.write(name, "x: 1\n");
        let run = project.run(&["--verbose", "a.md", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains("needs a Markdown or MDX file"),
            "{name}: {}",
            run.stderr
        );
    }
}

#[cfg(unix)]
#[test]
fn a_source_rule_reads_every_text_format() {
    let project = Project::new(
        &[("rule", &["source"])],
        "result = {'findings': [{'location': {'kind': 'file'}, 'message': r['source']}]}",
    );
    for (name, source) in [
        ("a.csv", "name,size\na,1\n"),
        ("a.eml", "Subject: Hello\n\nText\n"),
        ("a.html", "<p>Text</p>\n"),
        ("a.json", "{}\n"),
        ("a.jsonl", "{}\n"),
        ("a.mdx", "Text\n"),
        ("a.py", "x = 1\n"),
        ("a.rs", "fn main() {}\n"),
        (
            "a.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>\n",
        ),
        ("a.toml", "x = 1\n"),
        ("a.txt", "Text\n"),
        ("a.yaml", "x: 1\n"),
    ] {
        project.write(name, source);
        let run = project.json(&[name]);
        assert_eq!(run.code, Some(1), "{name}: {}{}", run.stdout, run.stderr);
        assert_eq!(run.findings(), [format!("{name}: team/rule: {source}")]);
    }
}

#[test]
fn a_path_keeps_the_name_that_the_user_gave() {
    let project = Project::new(
        &[("rule", &["source"])],
        "result = {'findings': [{'location': {'kind': 'file'}, 'message': r['path']}]}",
    );
    project.write("real.md", "Text\n");
    std::os::unix::fs::symlink("real.md", project.0.path().join("link.md")).unwrap();
    assert_eq!(
        project.json(&["link.md"]).findings(),
        ["link.md: team/rule: link.md"]
    );
    // A file outside the configuration's directory has an absolute path.
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().canonicalize().unwrap().join("other.md");
    fs::write(&file, "Text\n").unwrap();
    let name = file.to_str().unwrap();
    let findings = project.json(&[name]).findings();
    assert!(findings[0].ends_with(name), "{findings:?}");
    assert!(Path::new(name).is_absolute());
}

#[test]
fn data_preserves_source_order_keys_and_scalar_roots() {
    let body = FIELDS
        .replace("front_matter", "data")
        .replace("['fields']", "['value']");
    for (encoding, worker) in [
        (
            "json",
            common::worker(
                "team",
                &format!("{body}\nresult = {{'findings': findings}}"),
            ),
        ),
        (
            "msgpack",
            MSGPACK.replace("BODY", &body.replace('\n', "\n        ")),
        ),
    ] {
        let project = encoded(encoding, &[("rule", &["data"])], &worker);
        for (path, source, expected) in [
            (
                "a.yml",
                "on: 'push' # trigger\na/b~: [é]\n",
                json!([{"on":"push","a/b~":["é"]},[["",null,null],["/on","on","'push'"],["/a~1b~0","a/b~",null],["/a~1b~0/0",null,"é"]]]),
            ),
            (
                "a.json",
                r#"[{"a":{"old":1},"z":"é","a":2}]"#,
                json!([[{"z":"é","a":2}],[["",null,null],["/0",null,null],["/0/z","\"z\"","\"é\""],["/0/a","\"a\"","2"]]]),
            ),
            ("a.json", "null", json!([null, [["", null, "null"]]])),
            ("a.yaml", "false\n", json!([false, [["", null, "false"]]])),
            ("a.yaml", "", json!([null, [["", null, null]]])),
        ] {
            project.write(path, source);
            let run = project.json(&[path]);
            let findings = run.findings();
            assert_eq!(findings.len(), 1, "{}{}", run.stdout, run.stderr);
            let message = findings[0]
                .strip_prefix(&format!("{path}: team/rule: "))
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(message).unwrap(),
                expected,
                "{encoding} {source}"
            );
        }
    }
}

#[test]
fn only_data_rules_fail_or_skip_when_data_is_unavailable() {
    let project = Project::new(
        &[
            ("first", &["data"]),
            ("second", &["source", "data"]),
            ("text", &["source"]),
        ],
        "result = {'findings': [{'location': {'kind': 'file'}, 'message': 'ran'}]}",
    );
    for path in ["a.json", "a.yaml", "a.md", "a.csv", "a.jsonl"] {
        let malformed = matches!(path, "a.json" | "a.yaml");
        project.write(path, if malformed { "[" } else { "1" });
        let run = project.json(&["--verbose", path]);
        assert_eq!(
            run.findings(),
            [format!("{path}: team/text: ran")],
            "{}{}",
            run.stdout,
            run.stderr
        );
        if malformed {
            let failures = run.failures().join("\n");
            for rule in ["team/first", "team/second"] {
                assert!(failures.contains(rule), "{failures}");
            }
        } else {
            assert!(
                run.stderr.contains("needs a YAML or JSON file"),
                "{}",
                run.stderr
            );
        }
    }
}

#[test]
fn a_data_rule_can_report_both_the_key_and_the_value_without_source() {
    let project = Project::new(
        &[("rule", &["data"])],
        "
assert 'source' not in r
at = r['data']['locations'][1]
result = {'findings': [{'location': {'kind': 'source', 'span': at[k]}, 'message': k}
                       for k in ('key', 'value')]}
",
    );
    for (path, source, column) in [
        ("a.yml", "name: 'Café'\n", 7),
        ("a.json", r#"{"name":"Café"}"#, 9),
    ] {
        project.write(path, source);
        let run = project.run(&[path]);
        let key = if path == "a.json" { 2 } else { 1 };
        for (position, label) in [(key, "key"), (column, "value")] {
            assert!(
                run.stdout
                    .contains(&format!("{path}:1:{position}: error: team/rule: {label}")),
                "{}{}",
                run.stdout,
                run.stderr
            );
        }
    }
}

#[test]
fn data_rejects_rounded_integers_in_either_encoding() {
    for (encoding, worker) in [
        ("json", common::worker("team", "result = {'findings': []}")),
        ("msgpack", MSGPACK.replace("BODY", "findings = []")),
    ] {
        let project = encoded(encoding, &[("rule", &["data"])], &worker);
        project.write("a.json", "[18446744073709551617]");
        let run = project.json(&["a.json"]);
        assert!(
            run.failures().join("\n").contains("64 bits"),
            "{}",
            run.stdout
        );
    }
}

#[test]
fn data_limits_repeated_pointer_prefixes() {
    let project = Project::new(&[("rule", &["data"])], "result = {'findings': []}");
    let source = format!(r#"{{"{}":[{}0]}}"#, "x".repeat(65536), "0,".repeat(550));
    for path in ["a.json", "a.yml"] {
        project.write(path, &source);
        let run = project.json(&[path]);
        assert!(
            run.failures().join("\n").contains("32 MiB"),
            "{}",
            run.stdout
        );
    }
}

#[test]
fn markdown_workers_share_the_front_matter_prose_scope() {
    let project = Project::new(
        &[("body", &["prose"]), ("both", &["prose", "front_matter"])],
        "
result = {'findings': [{'location': {'kind': 'file'}, 'message': r['prose']['text'].strip()}]}
",
    );
    project.write(
        "a.md",
        "---\ntitle: One\nsummary: Two\nslug: skip\n---\nThree",
    );
    let mut defaults = project.json(&["a.md"]).findings();
    defaults.sort();
    assert_eq!(
        defaults,
        ["a.md: team/body: Three", "a.md: team/both: Three"]
    );
    project.configure(&json!({
        "rules":{"team/body":{}, "team/both":{}},
        "overrides":[{"files":["a.md"], "rules": {}, "structured":{"front_matter_fields":["title","summary"]}}]
    }));
    let mut findings = project.json(&["a.md"]).findings();
    findings.sort();
    assert_eq!(
        findings,
        [
            "a.md: team/body: One Two Three",
            "a.md: team/both: One Two Three"
        ]
    );
}

#[tokio::test]
async fn model_observation_example_reuses_only_within_a_grant() {
    let python = Path::new(env!("CARGO_MANIFEST_DIR")).join("../python");
    let mut command = tokio::process::Command::new("python3");
    command
        .current_dir(python.join("tests"))
        .env("PYTHONPATH", python)
        .env("OMNICALIBER_CLI", env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["-m", "unittest", "test_model_observation.NativeHostTests"])
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(180), command.output())
        .await
        .expect("model observation test timed out")
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn catalog_project() -> Project {
    Project::new(
        &[("catalog", &["source"])],
        r"
def ask(action, **kwargs):
    call = dict(operation='cache@1', id=action, source='catalog', revision='v1',
                ttl_seconds=300, action=action, **kwargs)
    print(json.dumps(call), flush=True)
    return json.loads(sys.stdin.readline())['result']
answer = ask('get', plugin='someone-else')
if answer['status'] == 'hit':
    assert answer['value'] == 'computed'
    status = 'reused'
else:
    import time
    time.sleep(0.15)
    status = ask('put', value='computed')['status']
result = {'findings': [{'location': {'kind': 'file'}, 'message': status}]}
",
    )
}

#[tokio::test]
async fn document_worker_reuses_an_observation_only_within_its_grant() {
    let project = catalog_project();
    project.write("first.md", "A");
    project.write("second.md", "B");
    let check = |project: &Project, scope: Option<&str>| {
        let mut command = project.command(&["--jobs", "1", "first.md", "second.md"]);
        if let Some(scope) = scope {
            command.args(["--worker-cache", "store", "--worker-cache-scope", scope]);
        }
        let mut process = tokio::process::Command::from(command);
        process.kill_on_drop(true);
        async move {
            let output = tokio::time::timeout(std::time::Duration::from_secs(30), process.output())
                .await
                .expect("worker cache test timed out")
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(1),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        }
    };
    assert_eq!(check(&project, None).await.matches("disabled").count(), 2);
    assert!(!project.0.path().join("store").exists());
    let first = check(&project, Some("local")).await;
    assert!(
        first.contains("stored") && first.contains("reused"),
        "{first}"
    );
    assert_eq!(
        check(&project, Some("local"))
            .await
            .matches("reused")
            .count(),
        2
    );
    let (left, right) = tokio::join!(check(&project, Some("ci")), check(&project, Some("ci")));
    let combined = format!("{left}{right}");
    assert_eq!(combined.matches("stored").count(), 1, "{combined}");
    assert_eq!(combined.matches("reused").count(), 3, "{combined}");
}

async fn in_checkout(root: &Path, program: &str, args: &[&str]) -> std::process::Output {
    let mut command = tokio::process::Command::new(program);
    command.current_dir(root).args(args).kill_on_drop(true);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "OMNICALIBER_CACHE_DIR",
    ] {
        command.env_remove(name);
    }
    tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .expect("worktree command timed out")
        .unwrap()
}

async fn worktree_check(root: &Path, args: &[&str]) -> String {
    let flags = [
        &["check", "--no-env-file", "--verbose", "note.md"][..],
        args,
    ]
    .concat();
    let output = in_checkout(root, env!("CARGO_BIN_EXE_omnicaliber"), &flags).await;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[tokio::test]
async fn worktree_cache_shares_exact_views_and_only_granted_worker_data() {
    let project = catalog_project();
    project.configure(&json!({"cache":{"scope":"repository"},"rules":{"team/catalog":{}, "omnicaliber/no-em-dash":{}}}));
    project.write("note.md", "a—b");
    let main = project.0.path();
    let shared = ["--worker-cache-scope", "development"];
    let outside = in_checkout(
        main,
        env!("CARGO_BIN_EXE_omnicaliber"),
        &["check", "note.md"],
    )
    .await;
    assert_eq!(outside.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&outside.stderr).contains("requires a Git worktree"));
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "fixture",
        ],
        &["worktree", "add", "--detach", "two"],
        &["worktree", "add", "--detach", "three"],
    ] {
        let output = in_checkout(main, "git", args).await;
        assert!(output.status.success(), "{output:?}");
    }
    let two = main.join("two");
    let three = main.join("three");
    let bypass = worktree_check(main, &["--no-cache"]).await;
    assert!(bypass.contains("disabled") && !main.join(".git/omnicaliber-cache").exists());
    let first = worktree_check(main, &shared).await;
    assert!(
        first.contains("stored") && first.contains("0 hits, 1 misses"),
        "{first}"
    );
    let second = worktree_check(&two, &shared).await;
    assert!(
        second.contains("reused") && second.contains("1 hits, 0 misses"),
        "{second}"
    );
    let third = worktree_check(&three, &[]).await;
    assert!(
        third.contains("disabled") && third.contains("1 hits, 0 misses"),
        "{third}"
    );
    let other = worktree_check(
        &three,
        &[
            "--worktree-cache",
            "other",
            "--worker-cache-scope",
            "development",
        ],
    )
    .await;
    assert!(
        other.contains("stored") && other.contains("0 hits, 1 misses"),
        "{other}"
    );
    fs::write(three.join("note.md"), "changed—text").unwrap();
    let changed = worktree_check(&three, &shared).await;
    assert!(
        changed.contains("reused") && changed.contains("0 hits, 1 misses"),
        "{changed}"
    );
    assert!(!three.join(".omnicaliber-cache").exists());
    let explicit = worktree_check(&two, &["--cache-dir", "custom"]).await;
    assert!(
        explicit.contains("0 hits, 1 misses") && two.join("custom/views").exists(),
        "{explicit}"
    );
    let path = two.join("omnicaliber.json");
    let mut local: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    local["cache"]["scope"] = json!("worktree");
    fs::write(path, local.to_string()).unwrap();
    let isolated = worktree_check(&two, &[]).await;
    assert!(
        isolated.contains("disabled") && isolated.contains("0 hits, 1 misses"),
        "{isolated}"
    );
}
