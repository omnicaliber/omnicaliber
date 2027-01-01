//! `omnicaliber/sync` through `omnicaliber check`: values linked across
//! languages, broken links, suppressions, report evidence, and co-change
//! against a Git base (ADR 0052).
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;
use std::{fs, path::PathBuf, process::Output};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str, rules: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("omnicaliber-sync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let fixture = Self(root);
        let config = common::only_text(&format!(r#"{{"rules": {{{rules}}}}}"#));
        fixture.write("omnicaliber.json", &config);
        fixture
    }

    fn write(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn check(&self, args: &[&str], files: &[&str]) -> Output {
        self.invoke(
            &[
                &["check", "--no-env-file", "--config", "omnicaliber.json"],
                args,
                &["--"],
                files,
            ]
            .concat(),
        )
    }

    fn invoke(&self, args: &[&str]) -> Output {
        Self::invoke_from(&self.0, args)
    }

    fn invoke_from(dir: &std::path::Path, args: &[&str]) -> Output {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.kill_on_drop(true).current_dir(dir).args(args);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
                    .await
                    .unwrap_or_else(|_| panic!("command timed out for {args:?}"))
                    .unwrap()
            })
    }

    fn json(&self, files: &[&str]) -> serde_json::Value {
        self.json_with(&[], files)
    }

    fn json_with(&self, args: &[&str], files: &[&str]) -> serde_json::Value {
        let output = self.check(&[args, &["--output-format", "json"]].concat(), files);
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!("{error}: {}", text(&output));
        })
    }

    fn git(&self, args: &[&str]) {
        let output = std::process::Command::new("git")
            .current_dir(&self.0)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {}", text(&output));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SYNC: &str = r#""omnicaliber/sync": {"enabled": true}"#;

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn equal_values_pass_across_languages_and_formats() {
    let fixture = Fixture::new("equal", SYNC);
    fixture.write(
        "server/limits.rs",
        "\
// omnicaliber-sync: /web/limits.ts#MAX_UPLOAD_BYTES
pub const MAX_UPLOAD_BYTES: u64 = 10_000_000;
/// omnicaliber-sync: /web/limits.ts
pub const RATIO: f64 = 0.50;
// omnicaliber-sync: /web/limits.ts
pub const GREETING: &str = \"x\\u{e9}y\\n\";
",
    );
    fixture.write(
        "web/limits.ts",
        "\
// omnicaliber-sync: /config/limits.yaml#upload.max_bytes
export const MAX_UPLOAD_BYTES = 1e7;
export const RATIO = 5e-1;
export const GREETING = 'x\\xe9y\\n';
",
    );
    fixture.write(
        "config/limits.yaml",
        "upload:\n  # omnicaliber-sync: /api/limits.py#MAX_UPLOAD_BYTES\n  max_bytes: 10000000\n",
    );
    fixture.write(
        "api/limits.py",
        "# omnicaliber-sync: limits.json#upload.max_bytes\nMAX_UPLOAD_BYTES = 10_000_000.0\n",
    );
    fixture.write("api/limits.json", r#"{"upload": {"max_bytes": 10000000}}"#);
    let output = fixture.check(
        &[],
        &[
            "server/limits.rs",
            "web/limits.ts",
            "config/limits.yaml",
            "api/limits.py",
            "api/limits.json",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

#[test]
fn mismatches_report_both_values_and_cite_the_target() {
    let fixture = Fixture::new("mismatch", SYNC);
    fixture.write(
        "server/limits.rs",
        "// omnicaliber-sync: /web/limits.ts\npub const MAX_UPLOAD_BYTES: u64 = 10_000_000;\n",
    );
    fixture.write(
        "web/limits.ts",
        "export const MAX_UPLOAD_BYTES = 20_000_000;\n",
    );
    fixture.write(
        "api/limits.py",
        "# omnicaliber-sync: limits.json#upload.max_bytes\nMAX = 1000\n",
    );
    fixture.write("api/limits.json", r#"{"upload": {"max_bytes": "1000"}}"#);
    let output = fixture.check(&[], &["server/limits.rs", "api/limits.py"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let diagnostics = text(&output);
    assert!(
        diagnostics.contains(
            "server/limits.rs:1:4: error: omnicaliber/sync: `MAX_UPLOAD_BYTES` is 10000000 here but 20000000 in `web/limits.ts#MAX_UPLOAD_BYTES`"
        ),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("`MAX` is the number 1000 here but the string \"1000\" in `api/limits.json#upload.max_bytes`"),
        "{diagnostics}"
    );

    let report = fixture.json(&["server/limits.rs"]);
    let artifact = &report["artifacts"][0];
    let finding = &artifact["findings"][0];
    assert_eq!(finding["rule_id"], "omnicaliber/sync", "{report}");
    let related = finding["related"].to_string();
    assert!(related.contains("web/limits.ts"), "{report}");
    let input = &artifact["inputs"]["omnicaliber/sync"]["web/limits.ts"];
    assert_eq!(input["source"], "linked", "{report}");
    assert!(input["snapshot"].is_object(), "{report}");
}

#[test]
fn directories_and_globs_find_directives_in_code_toml_and_workflows() {
    let fixture = Fixture::new("discovery", SYNC);
    fixture.write("limits.py", "LIMIT = 5\n");
    let files = [
        (
            ".github/workflows/ci.yml",
            "# omnicaliber-sync: /limits.py#LIMIT\nlimit: 6\n",
        ),
        (
            "app/limits.ts",
            "// omnicaliber-sync: /limits.py#LIMIT\nexport const LIMIT = 6;\n",
        ),
        (
            "app/limits.toml",
            "# omnicaliber-sync: /limits.py#LIMIT\nlimit = 6\n",
        ),
        (
            "app/generated/limits.rs",
            "// omnicaliber-sync: /limits.py#LIMIT\nconst LIMIT: u8 = 6;\n",
        ),
    ];
    for (path, source) in files {
        fixture.write(path, source);
    }
    let mismatched = |inputs: &[&str]| -> Vec<String> {
        fixture.json(inputs)["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|artifact| !artifact["findings"].as_array().unwrap().is_empty())
            .map(|artifact| artifact["path"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        mismatched(&["."]),
        [
            ".github/workflows/ci.yml",
            "app/generated/limits.rs",
            "app/limits.toml",
            "app/limits.ts",
        ]
    );
    assert_eq!(mismatched(&["app/*.ts"]), ["app/limits.ts"]);

    fixture.write(".gitignore", "generated/\n");
    fixture.write(
        "omnicaliber.json",
        &format!(r#"{{"exclude": ["**/*.toml"], "rules": {{{SYNC}}}}}"#),
    );
    assert_eq!(
        mismatched(&["."]),
        [".github/workflows/ci.yml", "app/limits.ts"]
    );
}

#[test]
fn broken_links_have_distinct_outcomes() {
    let fixture = Fixture::new("broken", SYNC);
    fixture.write(
        "a.ts",
        "\
// omnicaliber-sync: missing.ts
export const A = 1;
// omnicaliber-sync: b.ts#NOPE
export const B = 1;
// omnicaliber-sync: b.ts#TWICE
export const C = 1;
// omnicaliber-sync: b.ts
export const D = 2 * 3;
// omnicaliber-sync: b.ts#E
export const E = 1;
",
    );
    fixture.write(
        "b.ts",
        "export const TWICE = 1;\nexport let TWICE = 2;\nexport const D = 6;\nexport const E = MAX;\n",
    );
    let output = fixture.check(&[], &["a.ts"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let diagnostics = text(&output);
    for expected in [
        "`missing.ts` doesn't exist",
        "`b.ts` declares no `NOPE`",
        "`b.ts` declares `TWICE` 2 times",
        "`D` isn't a literal value",
        "`E` in `b.ts` isn't a literal value",
    ] {
        assert!(diagnostics.contains(expected), "{expected}: {diagnostics}");
    }

    fixture.write("c.py", "# omnicaliber-sync: c.go#A\nA = 1\n");
    fixture.write("c.go", "package c\nconst A = 1\n");
    let output = fixture.check(&[], &["c.py"]);
    let diagnostics = text(&output);
    assert_ne!(output.status.code(), Some(0), "{diagnostics}");
    assert!(
        diagnostics
            .contains("no first-party omnicaliber/declarations@1 provider reads `.go` files"),
        "{diagnostics}"
    );
}

#[test]
fn suppressions_apply_to_one_directive_and_other_rules_share_the_artifact() {
    let fixture = Fixture::new(
        "suppress",
        &format!(r#"{SYNC}, "omnicaliber/no-em-dash": {{"enabled": true}}"#),
    );
    fixture.write(
        "a.toml",
        "\
# omnicaliber-disable-next-line omnicaliber/sync
# omnicaliber-sync: b.toml
first = 1
# omnicaliber-sync: b.toml
second = 1
",
    );
    fixture.write("b.toml", "first = 2\nsecond = 2\n");
    fixture.write("notes.md", "Plain prose with no links.\n");
    let report = fixture.json(&["a.toml", "notes.md"]);
    let artifacts = report["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 2, "{report}");
    let toml = artifacts
        .iter()
        .find(|artifact| artifact["path"] == "a.toml")
        .unwrap();
    let findings = toml["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{report}");
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("`second`"),
        "{report}"
    );
    assert_eq!(
        toml["selected"],
        serde_json::json!(["omnicaliber/sync"]),
        "{report}"
    );
    // No other rule reads TOML, and the report says so.
    assert!(
        toml["skipped"]
            .to_string()
            .contains("omnicaliber/no-em-dash"),
        "{report}"
    );
    // Markdown has comments for blocks and labels, so sync applies.
    let markdown = artifacts
        .iter()
        .find(|artifact| artifact["path"] == "notes.md")
        .unwrap();
    let selected = markdown["selected"].to_string();
    assert!(
        selected.contains("omnicaliber/sync") && selected.contains("omnicaliber/no-em-dash"),
        "{report}"
    );
    assert!(
        markdown["findings"].as_array().unwrap().is_empty(),
        "{report}"
    );
}

#[test]
fn files_no_provider_reads_are_out_of_scope_anywhere() {
    let fixture = Fixture::new("scope", SYNC);
    let outside =
        std::env::temp_dir().join(format!("omnicaliber-sync-notes-{}.txt", std::process::id()));
    fs::write(&outside, "Notes\n").unwrap();
    let output = fixture.check(&[], &[outside.to_str().unwrap()]);
    let _ = fs::remove_file(&outside);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

#[test]
fn a_target_change_is_seen_on_the_next_run() {
    let fixture = Fixture::new("rerun", SYNC);
    fixture.write("a.rs", "// omnicaliber-sync: b.py\nconst A: u8 = 1;\n");
    fixture.write("b.py", "A = 1\n");
    let output = fixture.check(&[], &["a.rs"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    fixture.write("b.py", "A = 2\n");
    let output = fixture.check(&[], &["a.rs"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
}

const EVENTS: &str = "\
# omnicaliber-sync-begin: /docs/events.md#event-list
EVENTS = [\"created\", \"deleted\"]
# omnicaliber-sync-end
";
const EVENTS_ARCHIVED: &str = "\
# omnicaliber-sync-begin: /docs/events.md#event-list
EVENTS = [\"created\", \"deleted\", \"archived\"]
# omnicaliber-sync-end
";
const DOCS: &str = "\
# Events

<!-- omnicaliber-label: event-list -->
- `created`
- `deleted`
<!-- omnicaliber-label-end -->
";
const DOCS_ARCHIVED: &str = "\
# Events

<!-- omnicaliber-label: event-list -->
- `created`
- `deleted`
- `archived`
<!-- omnicaliber-label-end -->
";

/// A repository whose first commit holds the block and its labeled target.
fn history(name: &str) -> Fixture {
    let fixture = Fixture::new(name, SYNC);
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("server/events.py", EVENTS);
    fixture.write("docs/events.md", DOCS);
    fixture.commit("Add events");
    fixture
}

fn checks(report: &serde_json::Value) -> Vec<String> {
    report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|artifact| artifact["findings"].as_array().unwrap())
        .map(|finding| finding["finding_code"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn co_change_reports_a_block_changed_without_its_target() {
    let fixture = history("co-change");
    // Without a base, existence runs and co-change is a recorded omission.
    fixture.write("server/events.py", EVENTS_ARCHIVED);
    let report = fixture.json(&["server/events.py"]);
    assert!(checks(&report).is_empty(), "{report}");
    let base = &report["artifacts"][0]["inputs"]["omnicaliber/sync"]["base"];
    assert_eq!(base["evaluation"]["co_change"], "not-run", "{report}");

    // Squash style: compare the uncommitted change with HEAD.
    let output = fixture.check(&["--base", "HEAD"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("this block changed since base `HEAD`")
            && text(&output).contains("`docs/events.md#event-list` didn't"),
        "{}",
        text(&output)
    );
    let report = fixture.json_with(&["--base", "HEAD"], &["server/events.py"]);
    let inputs = &report["artifacts"][0]["inputs"]["omnicaliber/sync"];
    assert_eq!(inputs["base"]["evaluation"]["co_change"], "run", "{report}");
    assert_eq!(inputs["base:docs/events.md"]["source"], "base", "{report}");

    // Updating the target too passes, committed or not.
    fixture.write("docs/events.md", DOCS_ARCHIVED);
    assert_eq!(
        checks(&fixture.json_with(&["--base", "HEAD"], &["server/events.py"])),
        [""; 0]
    );
    fixture.commit("Archive events");
    assert_eq!(
        checks(&fixture.json_with(&["--base", "HEAD~1"], &["server/events.py"])),
        [""; 0]
    );
}

#[test]
fn co_change_compares_with_the_merge_base() {
    let fixture = history("merge-base");
    fixture.git(&["checkout", "-q", "-b", "feature"]);
    fixture.write("server/events.py", EVENTS_ARCHIVED);
    fixture.commit("Archive events in code");
    // `main` moves on and edits the docs after the branch point.
    fixture.git(&["checkout", "-q", "main"]);
    fixture.write(
        "docs/events.md",
        &DOCS.replace("- `deleted`", "- `deleted` (soft)"),
    );
    fixture.commit("Describe deletion");
    fixture.git(&["checkout", "-q", "feature"]);
    // The merge-base is the first commit, where the label matched the
    // feature branch's, so the feature changed the block alone.
    let report = fixture.json_with(&["--base", "main"], &["server/events.py"]);
    assert_eq!(checks(&report), ["not-updated"], "{report}");
}

#[test]
fn co_change_ignores_directive_only_edits_and_new_pairs() {
    let fixture = history("directive-only");
    fixture.write(
        "server/events.py",
        &EVENTS.replace("/docs/events.md", "../docs/events.md"),
    );
    fixture.write(
        "server/new.py",
        "# omnicaliber-sync-begin: /docs/new.md\nNEW = 1\n# omnicaliber-sync-end\n",
    );
    fixture.write("docs/new.md", "New\n");
    let report = fixture.json_with(&["--base", "HEAD"], &["server/events.py", "server/new.py"]);
    assert!(checks(&report).is_empty(), "{report}");
}

#[test]
fn co_change_follows_renames_and_reports_deleted_targets() {
    // Enough unchanged lines for Git to detect the rename despite the edit.
    let context = "\"\"\"Event names shared with the docs.\"\"\"\n\nimport enum\nimport typing\n\nDEFAULT = \"created\"\nLIMIT = 100\n\n";
    let fixture = Fixture::new("rename", SYNC);
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("server/events.py", &format!("{context}{EVENTS}"));
    fixture.write("docs/events.md", DOCS);
    fixture.commit("Add events");
    fixture.git(&["mv", "server/events.py", "server/event_names.py"]);
    fixture.git(&["mv", "docs/events.md", "docs/event-names.md"]);
    fixture.write(
        "server/event_names.py",
        &format!(
            "{context}{}",
            EVENTS_ARCHIVED.replace("/docs/events.md", "/docs/event-names.md")
        ),
    );
    fixture.commit("Rename and archive");
    let report = fixture.json_with(&["--base", "HEAD~1"], &["server/event_names.py"]);
    assert_eq!(checks(&report), ["not-updated"], "{report}");
    let inputs = &report["artifacts"][0]["inputs"]["omnicaliber/sync"];
    assert_eq!(
        inputs["base:docs/event-names.md"]["path"], "docs/events.md",
        "{report}"
    );

    fs::remove_file(fixture.0.join("docs/event-names.md")).unwrap();
    let report = fixture.json_with(&["--base", "HEAD~1"], &["server/event_names.py"]);
    assert_eq!(checks(&report), ["missing-file"], "{report}");
}

#[test]
fn a_move_git_cannot_pair_leaves_co_change_incomplete() {
    let fixture = history("ambiguous-move");
    // Rewritten too much for Git's rename detection.
    fixture.git(&["mv", "server/events.py", "server/names.py"]);
    let rewritten = (0..12)
        .map(|index| format!("HANDLER_{index} = \"handle_{index}\""))
        .collect::<Vec<_>>()
        .join("\n");
    let rewritten = format!("{rewritten}\n");
    fixture.write("server/names.py", &format!("{rewritten}{EVENTS_ARCHIVED}"));
    let output = fixture.check(&["--base", "HEAD"], &["server/names.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains(
            "`server/events.py`, deleted since then, had the same block, so it may have moved"
        ),
        "{}",
        text(&output)
    );
}

#[test]
fn an_unresolvable_base_leaves_co_change_incomplete() {
    let fixture = history("unresolvable");
    fixture.write("server/events.py", EVENTS_ARCHIVED);
    let output = fixture.check(&["--base", "no-such-branch"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("co-change incomplete: base `no-such-branch` couldn't be resolved"),
        "{}",
        text(&output)
    );
}

/// A decision server whose answer each test sets, recording every request.
struct Decisions {
    endpoint: String,
    requests: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    answer: std::sync::Arc<std::sync::Mutex<(u16, serde_json::Value)>>,
}

impl Decisions {
    fn start() -> Self {
        Self::with_first_response(None)
    }

    fn with_first_response(mut first: Option<(u16, serde_json::Value)>) -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1/systemone", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let answer = std::sync::Arc::new(std::sync::Mutex::new((200, serde_json::json!({}))));
        let (recorded, answered) = (requests.clone(), answer.clone());
        // Detached: the server lives until the test process exits.
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let mut data = Vec::new();
                let header_end = loop {
                    let mut bytes = [0; 4096];
                    let count = socket.read(&mut bytes).unwrap();
                    data.extend_from_slice(&bytes[..count]);
                    if let Some(index) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        break index + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&data[..header_end]).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                while data.len() < header_end + length {
                    let mut bytes = [0; 4096];
                    let count = socket.read(&mut bytes).unwrap();
                    data.extend_from_slice(&bytes[..count]);
                }
                recorded
                    .lock()
                    .unwrap()
                    .push(serde_json::from_slice(&data[header_end..header_end + length]).unwrap());
                let (status, body) = first
                    .take()
                    .unwrap_or_else(|| answered.lock().unwrap().clone());
                let body = body.to_string();
                write!(
                    socket,
                    "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        Self {
            endpoint,
            requests,
            answer,
        }
    }

    fn answer(&self, violation: f64, sufficient: f64) {
        *self.answer.lock().unwrap() = (
            200,
            serde_json::json!({"answers": {
                "violation": {"type": "noul", "noul": violation},
                "sufficient": {"type": "noul", "noul": sufficient},
            }}),
        );
    }

    fn requests(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

/// A checkout whose block lists `archived` while the docs label doesn't.
fn consistency(name: &str, decisions: &Decisions) -> Fixture {
    let fixture = Fixture::new(name, "");
    fixture.write(
        "omnicaliber.json",
        &serde_json::json!({
            "rules": {"omnicaliber/sync-consistency": {}},
            "decisions": {
                "provider": "system-one",
                "endpoint": decisions.endpoint,
                "model": "tev1:4b",
                "max_retries": 0,
            },
        })
        .to_string(),
    );
    fixture.write("server/events.py", EVENTS_ARCHIVED);
    fixture.write("docs/events.md", DOCS);
    fixture
}

fn judged(fixture: &Fixture, args: &[&str]) -> (Output, serde_json::Value) {
    let output = fixture.check(
        &[args, &["--output-format", "json", "--show-low-confidence"]].concat(),
        &["server/events.py"],
    );
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!("{error}: {}", text(&output));
    });
    (output, report)
}

#[test]
fn consistency_reports_disagreeing_regions_and_leaves_uncertainty_incomplete() {
    let decisions = Decisions::start();
    let fixture = consistency("consistency", &decisions);
    decisions.answer(0.02, 0.97);
    let (output, report) = judged(&fixture, &["--no-cache"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(report["artifacts"][0]["findings"], serde_json::json!([]));

    decisions.answer(0.96, 0.95);
    let (output, report) = judged(&fixture, &["--no-cache"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{report}");
    assert_eq!(findings[0]["finding_code"], "inconsistent", "{report}");
    assert!(
        findings[0]["related"]
            .to_string()
            .contains("docs/events.md"),
        "{report}"
    );

    // An undecided judgment is incomplete, never a clean result.
    for (violation, sufficient, message) in [
        (0.5, 0.95, "the model is unsure"),
        (0.95, 0.3, "couldn't tell from their text alone"),
    ] {
        decisions.answer(violation, sufficient);
        let output = fixture.check(&["--no-cache"], &["server/events.py"]);
        assert_eq!(output.status.code(), Some(2), "{}", text(&output));
        assert!(text(&output).contains(message), "{}", text(&output));
        // The report names the undecided block and its scores, not the target twice.
        let output = text(&output);
        assert!(
            output.contains("server/events.py:1:3: omnicaliber/sync-consistency: the model"),
            "{output}"
        );
        assert!(
            output.contains(&format!(
                "whether this block and `docs/events.md#event-list` agree (violation {violation:.3}, sufficiency {sufficient:.3})"
            )),
            "{output}"
        );
        let (_, report) = judged(&fixture, &["--no-cache"]);
        let failure = &report["artifacts"][0]["failures"][0];
        assert_eq!(failure["status"], "inconclusive", "{report}");
        assert_eq!(failure["location"]["line"], 1, "{report}");
        assert_eq!(
            failure["related"][0]["CrossArtifact"]["artifact"]["path"], "docs/events.md",
            "{report}"
        );
    }
    // Both regions reach the model as data.
    let requests = decisions.requests.lock().unwrap();
    let state = requests[0]["state"].to_string();
    assert!(
        state.contains("archived") && state.contains("`deleted`"),
        "{state}"
    );
}

#[test]
fn budget_summary_includes_unreported_retries() {
    use serde_json::json;
    let decisions = Decisions::with_first_response(Some((500, json!({"error":"down"}))));
    let fixture = consistency("retry-cost", &decisions);
    let mut config: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.0.join("omnicaliber.json")).unwrap()).unwrap();
    config["decisions"]["max_retries"] = json!(1);
    fixture.write("omnicaliber.json", &config.to_string());
    fixture.write(
        "budget.json",
        r#"{"source":"test","models":{"tev1:4b":{
        "per_request":0.002,"input_per_million":0,"output_per_million":0,
        "bytes_per_token":4,"output_tokens":0}}}"#,
    );
    decisions.answer(0.02, 0.97);
    decisions.answer.lock().unwrap().1["usage"] = json!({"cost":0.01});
    let args = ["--no-cache", "--budget", "budget.json", "--quiet"];
    let (output, _) = judged(&fixture, &args);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(String::from_utf8_lossy(&output.stderr).contains(
        "2 requests (1 retry), cost $0.012 ($0.01 reported + $0.002 estimated for 1 unknown charge)"
    ), "{}", text(&output));

    assert!(text(&output).contains("pre-dispatch estimate $0.004"));
    let (unpriced, _) = judged(&fixture, &["--no-cache"]);
    assert!(
        text(&unpriced).contains("$0.01 reported"),
        "{}",
        text(&unpriced)
    );
    assert!(text(&unpriced).contains("estimate unavailable"));
    *decisions.answer.lock().unwrap() = (400, json!({"error":"rejected"}));
    let (output, _) = judged(&fixture, &args);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("1 request, cost $0.002 estimated (1 unknown charge)"),
        "{}",
        text(&output)
    );
}

#[test]
fn budget_summary_stays_short_and_preserves_partial_results() {
    use serde_json::{Value, json};
    let decisions = Decisions::start();
    let fixture = consistency("costs", &decisions);
    fixture.write(
        "budget.json",
        r#"{"source":"test","models":{"tev1:4b":{
        "per_request":0.000001,"input_per_million":0,"output_per_million":0,
        "bytes_per_token":4,"output_tokens":0}}}"#,
    );
    for n in 1..32 {
        fixture.write(
            &format!("server/events{n}.py"),
            &EVENTS_ARCHIVED.replace("archived", &format!("archived{n}")),
        );
    }
    let run = |flags: &[&str], status| {
        let output = fixture.check(
            &[
                &["--budget", "budget.json", "--output-format", "json"],
                flags,
            ]
            .concat(),
            &["server"],
        );
        assert_eq!(output.status.code(), Some(status), "{}", text(&output));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        (String::from_utf8(output.stderr).unwrap(), report)
    };
    decisions.answer(0.02, 0.97);
    decisions.answer.lock().unwrap().1["usage"] = json!({"cost":1e-8});
    let (stderr, report) = run(&[], 0);
    assert_eq!(report["gate"], "clean");
    assert_eq!(decisions.requests(), 32);
    assert!(
        stderr.contains("32 requests, cost $0.00000032 reported"),
        "{stderr}"
    );
    assert!(stderr.len() < 256, "{stderr}");

    let (stderr, _) = run(&["--quiet", "--verbose"], 0);
    assert!(
        stderr.contains("Cache utilization across all namespaces"),
        "{stderr}"
    );
    assert!(!stderr.contains("accounted_usd"), "{stderr}");
    assert_eq!(decisions.requests(), 32);
    assert!(
        stderr.contains("32 cache hits") && stderr.contains("0 requests, cost $0"),
        "{stderr}"
    );

    decisions.answer(0.96, 0.95);
    fixture.write(
        "server/bad.py",
        "# omnicaliber-sync-begin: /missing.md#absent\n",
    );
    let (stderr, report) = run(
        &[
            "--verbose",
            "--no-cache",
            "--accounting-report",
            "ledger.json",
        ],
        2,
    );
    assert!(
        stderr.contains("32 requests, cost $0.000032 estimated (32 unknown charges)"),
        "{stderr}"
    );
    assert!(!stderr.contains("accounted_usd"));
    assert!(
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file["findings"][0]["finding_code"] == "inconsistent")
    );
    let ledger: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("ledger.json")).unwrap()).unwrap();
    assert_eq!(ledger["entries"].as_array().unwrap().len(), 32);
    assert!(ledger["entries"][0]["reported_usd"].is_null());
}

#[test]
fn consistency_failures_and_budget_leave_the_check_incomplete() {
    let decisions = Decisions::start();
    let fixture = consistency("consistency-failure", &decisions);
    *decisions.answer.lock().unwrap() = (500, serde_json::json!({"error": "down"}));
    let output = fixture.check(&["--no-cache"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));

    decisions.answer(0.96, 0.95);
    fixture.write(
        "budget.json",
        r#"{"source": "test", "budget_usd": 0, "models": {"tev1:4b": {"per_request": 1,
        "input_per_million": 0, "output_per_million": 0, "bytes_per_token": 4, "output_tokens": 0}}}"#,
    );
    let before = decisions.requests();
    let output = fixture.check(
        &["--no-cache", "--budget", "budget.json"],
        &["server/events.py"],
    );
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("budget exhausted"),
        "{}",
        text(&output)
    );
    assert_eq!(decisions.requests(), before);
    assert!(text(&output).contains("0 requests, 1 skipped by budget, cost $0"));

    // A region over the size limit isn't sent.
    let before = decisions.requests();
    fixture.write(
        "server/events.py",
        &EVENTS_ARCHIVED.replace(
            "EVENTS = ",
            &format!("{}EVENTS = ", "# padding\n".repeat(1_000)),
        ),
    );
    let output = fixture.check(&["--no-cache"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("larger than 8192 bytes"),
        "{}",
        text(&output)
    );
    assert_eq!(decisions.requests(), before);

    // An unclosed block isn't judged either.
    fixture.write(
        "server/events.py",
        "# omnicaliber-sync-begin: /docs/events.md#event-list\nA = 1\n",
    );
    let output = fixture.check(&["--no-cache"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("not judged: "), "{}", text(&output));
    fixture.write("server/events.py", EVENTS_ARCHIVED);

    // A missing target isn't judged.
    fs::remove_file(fixture.0.join("docs/events.md")).unwrap();
    let output = fixture.check(&["--no-cache"], &["server/events.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("wasn't judged"), "{}", text(&output));
}

#[test]
fn consistency_reuses_cached_judgments_only_for_unchanged_regions() {
    let decisions = Decisions::start();
    let fixture = consistency("consistency-cache", &decisions);
    decisions.answer(0.96, 0.95);
    judged(&fixture, &["--rule-coverage"]);
    assert_eq!(decisions.requests(), 1);
    let (_, report) = judged(&fixture, &["--rule-coverage"]);
    assert_eq!(decisions.requests(), 1, "{report}");
    assert_eq!(
        report["artifacts"][0]["findings"][0]["finding_code"],
        "inconsistent"
    );
    // Text outside the label doesn't change the judged regions.
    fixture.write("docs/events.md", &DOCS.replace("# Events", "# Event names"));
    judged(&fixture, &[]);
    assert_eq!(decisions.requests(), 1);
    decisions.answer(0.02, 0.97);
    fixture.write("docs/events.md", DOCS_ARCHIVED);
    let (_, report) = judged(&fixture, &[]);
    assert_eq!(decisions.requests(), 2);
    assert!(
        report["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{report}"
    );
}

/// Each finding's rule and the source line that it starts on, in order.
fn lines(report: &serde_json::Value, source: &str) -> Vec<(String, usize)> {
    report["artifacts"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            let start = finding["fragments"][0]["span"]["start"].as_u64().unwrap();
            let start = usize::try_from(start).unwrap();
            (
                finding["rule_id"].as_str().unwrap().to_owned(),
                source[..start].matches('\n').count() + 1,
            )
        })
        .collect()
}

#[test]
fn mdx_links_values_and_blocks_and_holds_todos() {
    let fixture = Fixture::new(
        "mdx",
        &format!(r#"{SYNC}, "omnicaliber/todo-date": {{"enabled": true}}"#),
    );
    fixture.write(
        "limits.ts",
        "export const A = 1;\nexport const B = 2;\n// omnicaliber-label: list\nexport const C = 3;\n// omnicaliber-label-end\n",
    );
    let source = "{/* omnicaliber-sync: limits.ts#A */}
export const A = 1
// omnicaliber-sync: limits.ts
export const B = 3

{/* omnicaliber-sync-begin: limits.ts#list */}

Text.

{/* omnicaliber-sync-end */}

<Tab>
  {/* omnicaliber-sync-begin: limits.ts#none */}
  Text.
  {/* omnicaliber-sync-end */}
</Tab>

{/* TODO(2020-01-01): due */}

{/* omnicaliber-disable-next-line omnicaliber/todo-date */}
{/* TODO(2020-01-01): suppressed */}

{/* omnicaliber-sync: limits.ts#A */}

Text.
";
    fixture.write("page.mdx", source);
    let incoming = fixture.json(&["limits.ts"]);
    let page = incoming["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "page.mdx")
        .unwrap();
    assert_eq!(page["findings"].as_array().unwrap().len(), 1);
    assert_eq!(page["findings"][0]["finding_code"], "value-mismatch");
    let report = fixture.json(&["page.mdx"]);
    let mut found = lines(&report, source);
    found.sort_by_key(|(_, line)| *line);
    let expected = [
        ("omnicaliber/sync", 3),
        ("omnicaliber/sync", 13),
        ("omnicaliber/todo-date", 18),
        ("omnicaliber/sync", 23),
    ]
    .map(|(rule, line)| (rule.to_owned(), line));
    assert_eq!(found, expected, "{report}");
    assert!(report["artifacts"][0]["skipped"].is_null(), "{report}");
}

#[test]
fn code_links_to_mdx_exports_and_labels() {
    let fixture = Fixture::new("mdx-target", SYNC);
    fixture.write(
        "page.mdx",
        "export const A = 2\n\n{/* omnicaliber-label: list */}\n\n- one\n\n{/* omnicaliber-label-end */}\n",
    );
    let source = "// omnicaliber-sync: page.mdx\nconst A = 1;\n// omnicaliber-sync-begin: page.mdx#list\nconst LIST = ['one'];\n// omnicaliber-sync-end\n";
    fixture.write("a.ts", source);
    let report = fixture.json(&["a.ts"]);
    assert_eq!(
        lines(&report, source),
        [("omnicaliber/sync".to_owned(), 1)],
        "{report}"
    );

    fixture.write("page.mdx", "export const A = 1\n\n<Tab>\n");
    let output = fixture.check(&[], &["a.ts"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("invalid MDX"), "{}", text(&output));
}

#[test]
fn malformed_mdx_is_never_reported_as_checked() {
    let fixture = Fixture::new("mdx-unread", SYNC);
    fixture.write("page.mdx", "{/* omnicaliber-sync-end */}\n\n<Tab>\n");
    let report = fixture.json(&["page.mdx"]);
    let artifact = &report["artifacts"][0];
    assert!(
        artifact["failures"].to_string().contains("invalid MDX"),
        "{report}"
    );
    assert_eq!(artifact["completed"], serde_json::json!([]), "{report}");
}

#[test]
fn a_named_format_decides_the_comment_syntax_of_checked_linked_and_base_files() {
    let fixture = Fixture::new("named-format", SYNC);
    let sync = "omnicaliber/sync".to_owned();
    for (format, open, close, file, target) in [
        ("markdown", "<!--", "-->", "page.mdx", "list.mdx"),
        ("mdx", "{/*", "*/}", "page.md", "list.md"),
    ] {
        let source = format!(
            "{open} omnicaliber-sync-begin: {target}#list {close}\n\nOne.\n\n{open} omnicaliber-sync-end {close}\n"
        );
        let label = format!(
            "{open} omnicaliber-label: list {close}\n\nOne.\n\n{open} omnicaliber-label-end {close}\n"
        );
        fixture.write(file, &source);
        fixture.write(target, &label);
        let named = ["--format", format];
        let report = fixture.json_with(&named, &[file]);
        assert!(lines(&report, &source).is_empty(), "{report}");
        assert!(report["artifacts"][0]["skipped"].is_null(), "{report}");

        fixture.write(target, "One.\n");
        let report = fixture.json_with(&named, &[file]);
        assert_eq!(lines(&report, &source), [(sync.clone(), 1)], "{report}");
        fixture.write(target, &label);
    }

    // The base is read as the same format, so the edited block is paired.
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.commit("base");
    let source = std::fs::read_to_string(fixture.0.join("page.mdx"))
        .unwrap()
        .replace("One", "Two");
    fixture.write("page.mdx", &source);
    let report = fixture.json_with(&["--format", "markdown", "--base", "HEAD"], &["page.mdx"]);
    assert_eq!(lines(&report, &source), [(sync, 1)], "{report}");

    // A rename keeps the named format, whatever the extensions.
    let source =
        "{/* omnicaliber-sync-begin: list.md */}\n\nOne.\n\n{/* omnicaliber-sync-end */}\n";
    fixture.write("old.txt", source);
    fixture.commit("text");
    fixture.git(&["mv", "old.txt", "new.txt"]);
    let source = source.replace("One", "Two");
    fixture.write("new.txt", &source);
    let report = fixture.json_with(&["--format", "mdx", "--base", "HEAD"], &["new.txt"]);
    assert_eq!(
        lines(&report, &source),
        [("omnicaliber/sync".to_owned(), 1)],
        "{report}"
    );

    // Plain text has no comments, whatever the extension.
    fixture.write("page.md", "<!-- omnicaliber-sync-end -->\n");
    let report = fixture.json_with(&["--format", "text"], &["page.md"]);
    assert_eq!(
        report["artifacts"][0]["skipped"][0]["rule"], "omnicaliber/sync",
        "{report}"
    );
}

#[test]
fn mdx_blocks_are_compared_with_the_base() {
    let fixture = Fixture::new("mdx-base", SYNC);
    let page = |text: &str| {
        format!(
            "{{/* omnicaliber-sync-begin: a.ts */}}\n\n{text}\n\n{{/* omnicaliber-sync-end */}}\n"
        )
    };
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("a.ts", "const A = 1;\n");
    fixture.write("page.mdx", &page("Before."));
    fixture.commit("base");
    let source = page("After.");
    fixture.write("page.mdx", &source);
    let report = fixture.json_with(&["--base", "HEAD"], &["page.mdx"]);
    assert_eq!(
        lines(&report, &source),
        [("omnicaliber/sync".to_owned(), 1)],
        "{report}"
    );

    // Comments in a malformed base can't be read, so nothing is compared.
    fixture.write("page.mdx", "<Tab>\n");
    fixture.commit("malformed");
    fixture.write("page.mdx", &source);
    let output = fixture.check(&["--base", "HEAD"], &["page.mdx"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("at the base: invalid MDX"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_bare_directive_that_hides_a_linked_source_finding_is_in_use() {
    let fixture = Fixture::new(
        "bare-directive",
        r#""omnicaliber/no-em-dash": {}, "omnicaliber/todo-date": {"options": {"today": "2026-12-10"}}, "omnicaliber/unused-suppression": {}"#,
    );
    let todo = "TODO(2020-01-01): remove this";
    for (file, source) in [
        (
            "line.md",
            format!("<!-- omnicaliber-disable-next-line -->\n<!-- {todo} -->\n"),
        ),
        (
            "region.md",
            format!("<!-- omnicaliber-disable -->\n\n<!-- {todo} -->\n"),
        ),
        (
            "line.mdx",
            format!("{{/* omnicaliber-disable-next-line */}}\n{{/* {todo} */}}\n"),
        ),
    ] {
        fixture.write(file, &source);
        for args in [&[][..], &["--fix"]] {
            let output = fixture.check(args, &[file]);
            assert_eq!(output.status.code(), Some(0), "{file}: {}", text(&output));
            assert_eq!(fs::read_to_string(fixture.0.join(file)).unwrap(), source);
        }
    }

    // Neither file has a TODO for the directive to hide.
    for (file, source) in [
        ("a.py", "# <!-- omnicaliber-disable-next-line -->\nx = 1\n"),
        (
            "a.html",
            "<!-- omnicaliber-disable-next-line -->\n<p>Text.</p>\n",
        ),
    ] {
        fixture.write(file, source);
        let output = fixture.check(&[], &[file]);
        assert_eq!(output.status.code(), Some(1), "{file}: {}", text(&output));
        assert!(text(&output).contains("omnicaliber/unused-suppression"));
    }
}

#[test]
fn a_linked_source_rule_spares_bare_directives_only_in_files_of_its_type() {
    let fixture = Fixture::new("bare-directive-type", "");
    fixture.write(
        "omnicaliber.json",
        &common::only_text(
            r#"{
            "facets": {"genre": {"signals": [
                {"type": "genre/adr@1", "paths": ["adr/**"]},
                {"type": "genre/guide@1", "paths": ["guides/**"]}
            ]}},
            "rules": {
                "omnicaliber/no-em-dash": {},
                "omnicaliber/todo-date": {"requires": "genre/adr@1", "options": {"today": "2026-12-10"}},
                "omnicaliber/unused-suppression": {}
            }
        }"#,
        ),
    );
    let todo = "<!-- TODO(2020-01-01): remove this -->\n";
    let source = format!("<!-- omnicaliber-disable-next-line -->\n{todo}");
    for (file, code, fixed) in [("adr/a.md", 0, source.as_str()), ("guides/a.md", 1, todo)] {
        fixture.write(file, &source);
        let output = fixture.check(&[], &[file]);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{file}: {}",
            text(&output)
        );
        let output = fixture.check(&["--fix"], &[file]);
        assert_eq!(output.status.code(), Some(0), "{file}: {}", text(&output));
        assert_eq!(fs::read_to_string(fixture.0.join(file)).unwrap(), fixed);
    }
}

#[test]
fn unused_directives_are_judged_beside_linked_source_rules() {
    let fixture = Fixture::new(
        "unused-directive",
        r#""omnicaliber/todo-date": {"options": {"today": "2026-12-10"}}, "omnicaliber/unused-suppression": {}"#,
    );
    for (file, source, fixed) in [
        (
            "bare.md",
            "<!-- omnicaliber-disable-next-line -->\nText.\n",
            "Text.\n",
        ),
        (
            "bare.mdx",
            "{/* omnicaliber-disable-next-line */}\n{/* TODO(2030-01-01): later */}\n",
            "{/* TODO(2030-01-01): later */}\n",
        ),
        (
            "stale.md",
            "<!-- omnicaliber-disable-next-line omnicaliber/todo-date -->\n<!-- TODO(2030-01-01): later -->\n",
            "<!-- TODO(2030-01-01): later -->\n",
        ),
    ] {
        fixture.write(file, source);
        let output = fixture.check(&[], &[file]);
        assert_eq!(output.status.code(), Some(1), "{file}: {}", text(&output));
        assert!(
            text(&output).contains("omnicaliber/unused-suppression"),
            "{file}: {}",
            text(&output)
        );
        let output = fixture.check(&["--fix"], &[file]);
        assert_eq!(output.status.code(), Some(0), "{file}: {}", text(&output));
        assert_eq!(fs::read_to_string(fixture.0.join(file)).unwrap(), fixed);
    }
}

#[test]
fn a_directive_on_a_block_is_in_use_whatever_the_base() {
    let fixture = Fixture::new(
        "directive-without-base",
        r#""omnicaliber/sync": {}, "omnicaliber/unused-suppression": {}"#,
    );
    let directive = "<!-- omnicaliber-disable-next-line omnicaliber/sync -->\n";
    let block = |target: &str, body: &str| {
        format!(
            "{directive}<!-- omnicaliber-sync-begin: {target} -->\n{body}\n<!-- omnicaliber-sync-end -->\n"
        )
    };
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("a.ts", "const A = 1;\n");
    fixture.write("page.md", &block("a.ts", "Before."));
    fixture.commit("base");
    fixture.write("page.md", &block("a.ts", "After."));
    for args in [&[][..], &["--base", "HEAD"]] {
        let output = fixture.check(args, &["page.md"]);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}", text(&output));
    }
    // The next change doesn't touch the block, so the directive hides nothing now.
    fixture.commit("change");
    for args in [&["--base", "HEAD"][..], &["--base", "HEAD", "--fix"]] {
        let output = fixture.check(args, &["page.md"]);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}", text(&output));
    }
    assert_eq!(
        fs::read_to_string(fixture.0.join("page.md")).unwrap(),
        block("a.ts", "After.")
    );
}

#[test]
fn one_failed_linked_source_rule_leaves_the_others_to_judge_directives() {
    let fixture = Fixture::new(
        "fix-beside-failed-rule",
        r#""omnicaliber/sync": {}, "omnicaliber/todo-date": {"options": {"today": "2026-12-10"}}, "omnicaliber/unused-suppression": {}"#,
    );
    let block =
        "<!-- omnicaliber-sync-begin: data.unknown -->\nText.\n<!-- omnicaliber-sync-end -->\n";
    let stale = "<!-- omnicaliber-disable-next-line omnicaliber/todo-date -->\n";
    fixture.write("data.unknown", "Text.\n");
    fixture.write("page.md", &format!("{block}\n{stale}Text.\n"));
    let output = fixture.check(&["--fix"], &["page.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert_eq!(
        fs::read_to_string(fixture.0.join("page.md")).unwrap(),
        format!("{block}\nText.\n"),
        "{}",
        text(&output)
    );
}

#[test]
fn unreadable_files_keep_findings_and_fail_each_linked_source_rule() {
    let fixture = Fixture::new(
        "unreadable",
        r#""omnicaliber/sync": {}, "omnicaliber/todo-date": {"options": {"today": "2026-12-10"}}, "omnicaliber/unique-values": {"options": {"unique": {"key": "$.id"}}}"#,
    );
    // The records don't parse, but the comment does.
    fixture.write("a.yaml", "# TODO(2020-01-01): remove this.\na: [\nb: 2\n");
    let report = fixture.json(&["a.yaml"]);
    let artifact = &report["artifacts"][0];
    assert_eq!(
        artifact["findings"][0]["rule_id"], "omnicaliber/todo-date",
        "{report}"
    );
    assert_ne!(artifact["failures"], serde_json::json!([]), "{report}");

    fs::write(fixture.0.join("a.md"), b"\xff\n").unwrap();
    let report = fixture.json(&["a.md"]);
    let failures = report["artifacts"][0]["failures"].to_string();
    for rule in ["omnicaliber/sync", "omnicaliber/todo-date"] {
        assert!(failures.contains(rule), "{rule}: {report}");
    }
}

/// A block that changed since the base, and the region it links. On disk the region
/// holds an unused directive, so it differs from the base until `--fix` removes it.
fn fixed_region(target: &str) -> (impl Fn(&str) -> String, impl Fn(&str) -> String) {
    let target = target.to_owned();
    (
        move |body: &str| {
            format!(
                "<!-- omnicaliber-sync-begin: {target}#events -->\n{body}\n<!-- omnicaliber-sync-end -->\n"
            )
        },
        |directive: &str| {
            format!(
                "<!-- omnicaliber-label: events -->\n{directive}Text.\n<!-- omnicaliber-label-end -->\n"
            )
        },
    )
}

const FIX_RULES: &str = r#""omnicaliber/sync": {}, "omnicaliber/unused-suppression": {}"#;
const UNUSED: &str = "<!-- omnicaliber-disable-next-line -->\n";

#[test]
fn fixing_a_file_that_links_itself_checks_the_fixed_text() {
    let fixture = Fixture::new("fix-self-link", FIX_RULES);
    let (block, region) = fixed_region("page.md");
    let page = |body: &str, directive: &str| format!("{}\n{}", block(body), region(directive));
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("page.md", &page("Before.", ""));
    fixture.commit("base");
    fixture.write("page.md", &page("After.", UNUSED));
    let output = fixture.check(&["--base", "HEAD", "--fix"], &["page.md"]);
    assert_eq!(
        fs::read_to_string(fixture.0.join("page.md")).unwrap(),
        page("After.", "")
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("omnicaliber/sync"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_file_checked_after_a_fix_reads_the_fixed_text_of_its_target() {
    let fixture = Fixture::new("fix-linked", FIX_RULES);
    let (block, region) = fixed_region("b.md");
    fixture.git(&["init", "-q", "-b", "main"]);
    fixture.write("a.md", &block("Before."));
    fixture.write("b.md", &region(""));
    fixture.write("c.md", &block("Before."));
    fixture.commit("base");
    fixture.write("a.md", &block("After."));
    fixture.write("b.md", &region(UNUSED));
    fixture.write("c.md", &block("After."));
    // `a.md` reads `b.md` before the run fixes it, and `c.md` reads it afterwards.
    let output = fixture.check(&["--base", "HEAD", "--fix"], &["a.md", "b.md", "c.md"]);
    assert_eq!(
        fs::read_to_string(fixture.0.join("b.md")).unwrap(),
        region("")
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("c.md:1:"), "{}", text(&output));
}

#[test]
fn a_linked_source_failure_neither_blocks_fixes_nor_judges_its_directives() {
    let fixture = Fixture::new(
        "fix-beside-failure",
        r#""omnicaliber/sync": {}, "omnicaliber/no-em-dash": {}, "omnicaliber/unused-suppression": {}"#,
    );
    let block =
        "<!-- omnicaliber-sync-begin: data.unknown -->\nText.\n<!-- omnicaliber-sync-end -->\n";
    let bare = "<!-- omnicaliber-disable-next-line -->\nText.\n";
    let stale = "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nText.\n";
    fixture.write("data.unknown", "Text.\n");
    fixture.write("page.md", &format!("{block}\n{bare}\n{stale}"));
    let output = fixture.check(&["--fix"], &["page.md"]);
    // The directive that names another rule is fixed. The rule that failed may have
    // needed the bare one, so it stays.
    assert_eq!(
        fs::read_to_string(fixture.0.join("page.md")).unwrap(),
        format!("{block}\n{bare}\nText.\n"),
        "{}",
        text(&output)
    );
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("omnicaliber/sync"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_suppressed_block_makes_no_model_call() {
    let decisions = Decisions::start();
    decisions.answer(0.96, 0.95);
    let fixture = consistency("consistency-suppressed", &decisions);
    fixture.write(
        "server/events.py",
        &format!("# omnicaliber-disable-next-line omnicaliber/sync-consistency: a quotation\n{EVENTS_ARCHIVED}"),
    );
    let (output, report) = judged(&fixture, &["--no-cache"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert_eq!(report["artifacts"][0]["findings"], serde_json::json!([]));
    assert_eq!(report["completion"], "complete", "{report}");
    assert_eq!(decisions.requests(), 0);
}

fn nested_values(name: &str) -> (Fixture, Fixture) {
    let outer = Fixture::new(name, SYNC);
    let inner = Fixture(outer.0.join("inner"));
    fs::create_dir_all(&inner.0).unwrap();
    fs::copy(
        outer.0.join("omnicaliber.json"),
        inner.0.join("omnicaliber.json"),
    )
    .unwrap();
    inner.write("setting.json", r#"{"max":201}"#);
    inner.write(
        "limit.py",
        "# omnicaliber-sync: /setting.json#max\nROOT_LINE_LIMIT = 200\n",
    );
    (outer, inner)
}

#[test]
fn incoming_values_stop_git_ignores_at_the_inner_checkout() {
    let (outer, inner) = nested_values("nested-git");
    outer.git(&["init", "-q"]);
    outer.write(".gitignore", "*.py\n");
    inner.git(&["init", "-q"]);
    inner.commit("Track the referring file");

    for args in [
        &["--no-cache"][..],
        &["--no-cache", "--pre-commit"],
        &["--cache-dir", ".cache"],
        &["--cache-dir", ".cache", "--pre-commit"],
    ] {
        let run = inner.check(args, &["setting.json"]);
        assert_eq!(run.status.code(), Some(1), "{args:?}: {}", text(&run));
        assert!(text(&run).contains("limit.py"), "{}", text(&run));
        assert!(text(&run).contains("omnicaliber/sync"), "{}", text(&run));
    }
}

#[test]
fn nested_jujutsu_workspace_stops_git_ignore_inheritance() {
    let f = Fixture::new("nested-jj", SYNC);
    f.git(&["init", "-q"]);
    f.write(".gitignore", "*.py\n");
    f.write("setting.json", r#"{"max":201}"#);
    f.write(
        "sub/limit.py",
        "# omnicaliber-sync: /setting.json#max\nROOT_LINE_LIMIT = 200\n",
    );
    assert!(f.check(&[], &["setting.json"]).status.success());

    fs::create_dir(f.0.join("sub/.jj")).unwrap();
    let run = f.check(&[], &["setting.json"]);
    assert_eq!(run.status.code(), Some(1), "{}", text(&run));
    assert!(text(&run).contains("limit.py"), "{}", text(&run));
}

#[test]
fn incoming_values_respect_local_git_ignores_even_for_tracked_files() {
    let (_outer, f) = nested_values("local-ignore");
    f.git(&["init", "-q"]);
    f.commit("Track the referring file");
    f.write(".gitignore", "*.py\n");
    assert!(f.check(&[], &["setting.json"]).status.success());
    assert_eq!(
        f.check(&["--no-ignore"], &["setting.json"]).status.code(),
        Some(1)
    );
}

#[test]
fn incoming_values_inherit_parent_git_ignores_outside_git() {
    let (outer, inner) = nested_values("no-git");
    outer.write(".gitignore", "*.py\n");
    assert!(inner.check(&[], &["setting.json"]).status.success());
    assert_eq!(
        inner
            .check(&["--no-ignore"], &["setting.json"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn shared_selection_errors_keep_both_paths_and_valid_findings() {
    let f = Fixture::new("incoming-errors", SYNC);
    let config = r#"{
        rules: {"omnicaliber/sync": {}, "omnicaliber/no-em-dash": {enabled: false}},
        overrides: [
            {files: ["bad*"], rules: {"omnicaliber/no-em-dash": {requires: "genre/other@1"}}},
            {files: ["*.py"], rules: {"omnicaliber/no-em-dash": {enabled: true}}}
        ]
    }"#;
    f.write("omnicaliber.json", &common::only_text(config));
    f.write("bad1.py", "");
    f.write("bad2.py", "");
    f.write("ok.py", "# omnicaliber-sync: b.json#B\nA = 1\n");
    f.write("b.json", r#"{"B":2}"#);
    let output = f.check(&["--output-format", "json"], &["b.json"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let artifact = |path: &str| {
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .unwrap()
    };
    for path in ["bad1.py", "bad2.py"] {
        assert!(
            artifact(path)["failures"][0]["message"]
                .as_str()
                .unwrap()
                .contains("reserved type genre/other@1")
        );
    }
    assert_eq!(artifact("ok.py")["findings"].as_array().unwrap().len(), 1);
}

#[test]
fn repeated_searches_refresh_inputs_and_respect_overlapping_overrides() {
    let f = Fixture::new("incoming-refresh", SYNC);
    let config = r#"{
        rules: {"omnicaliber/sync": {}},
        overrides: [
            {files: ["*.py"], rules: {"omnicaliber/sync": {enabled: false}}},
            {files: ["live*.py"], rules: {"omnicaliber/sync": {enabled: true}}}
        ]
    }"#;
    f.write("omnicaliber.json", &common::only_text(config));
    let check = |code| {
        let output = f.check(&[], &["b.json"]);
        assert_eq!(output.status.code(), Some(code), "{}", text(&output));
    };
    let link = "# omnicaliber-sync: b.json#B\nA = 1\n";
    f.write("b.json", r#"{"B":2}"#);
    f.write("disabled.py", link);
    f.write("live.py", "# omnicaliber-sync: b.json#B\nA = 2\n");
    check(0);
    f.write("live2.py", link);
    check(1);
    f.write(".ignore", "live2.py\n");
    check(0);
    f.write(".ignore", "");
    check(1);
    f.write("live2.py", &link.replace("b.json", "c.json"));
    check(0);
    f.write("b.json", r#"{"B":1}"#);
    check(1);
    fs::remove_file(f.0.join("live.py")).unwrap();
    check(0);
    fs::write(f.0.join("live2.py"), [0xff]).unwrap();
    check(2);
    fs::remove_file(f.0.join("live2.py")).unwrap();
    fs::remove_file(f.0.join("b.json")).unwrap();
    check(2);
}

#[test]
fn target_only_checks_cover_only_incoming_values() {
    let f = Fixture::new("incoming", SYNC);
    f.write(
        "a.py",
        "# omnicaliber-sync: /b.json#B\nA = 1\n# omnicaliber-sync: c.py#C\nD = 1\n",
    );
    f.write("b.json", r#"{"B":2}"#);
    f.write("c.py", "C = 2\n");
    let run = f.check(&[], &["b.json"]);
    assert_eq!(run.status.code(), Some(1), "{}", text(&run));
    assert!(text(&run).contains("a.py"));
    assert_eq!(
        f.check(&["--rule", "omnicaliber/sync"], &["b.json"])
            .status
            .code(),
        Some(1)
    );
    let report = f.json(&["b.json"]);
    let source = report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "a.py")
        .unwrap();
    assert_eq!(source["partial_values"], "omnicaliber/sync");
    assert_eq!(source["value_checks"].as_array().unwrap().len(), 1);
    assert_eq!(source["findings"].as_array().unwrap().len(), 1);
    f.write("b.json", r#"{"B":1}"#);
    assert!(f.check(&[], &["b.json"]).status.success());
    f.write("a.py", "# omnicaliber-sync: b.json#B\nA = compute()\n");
    assert!(
        f.json(&["b.json"])
            .to_string()
            .contains("local value is not literal")
    );
}

#[cfg(unix)]
#[test]
fn hook_refreshes_aliases_and_survives_a_corrupt_index() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new("aliases", SYNC);
    let args = ["--pre-commit", "--force-exclude"];
    f.write("pins.data", r#"{"B":2}"#);
    f.write("same.data", r#"{"B":1}"#);
    assert!(f.check(&args, &["pins.data"]).status.success());
    f.write("a.py", "# omnicaliber-sync: b.json#B\nA = 1\n");
    symlink("pins.data", f.0.join("b.json")).unwrap();
    for path in ["b.json", "pins.data"] {
        let cold = f.json_with(&["--pre-commit", "--force-exclude", "--no-cache"], &[path]);
        assert_eq!(f.json_with(&args, &[path]), cold);
        assert_eq!(f.check(&args, &[path]).status.code(), Some(1));
    }
    for entry in fs::read_dir(f.0.join(".omnicaliber-cache")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "index") {
            fs::write(path, "interrupted").unwrap();
        }
    }
    assert_eq!(f.check(&args, &["pins.data"]).status.code(), Some(1));
    fs::remove_file(f.0.join("b.json")).unwrap();
    symlink("same.data", f.0.join("b.json")).unwrap();
    assert!(f.check(&args, &["pins.data"]).status.success());
    f.write("other/b.json", r#"{"B":2}"#);
    f.write("a.py", "# omnicaliber-sync: current/b.json#B\nA = 1\n");
    symlink("other", f.0.join("current")).unwrap();
    assert_eq!(f.check(&args, &["current"]).status.code(), Some(1));
}

#[test]
fn discovery_keeps_findings_and_rejects_outside_baselines() {
    let f = Fixture::new("incoming-boundary", SYNC);
    f.git(&["init", "-q"]);
    f.write("a.py", "# omnicaliber-sync: /sub/b.py#B\nA = 1\n");
    f.write("sub/b.py", "B = 2\n");
    f.write("ignored.py", "# omnicaliber-sync: sub/b.py#B\nA = 3\n");
    f.write(".ignore", "ignored.py\n");
    fs::write(f.0.join("bad.py"), [0xff]).unwrap();
    let run = f.check(&[], &["sub/b.py"]);
    assert_eq!(run.status.code(), Some(2), "{}", text(&run));
    assert!(text(&run).contains("a.py"));
    assert!(!text(&run).contains("ignored.py"));
    fs::remove_file(f.0.join("bad.py")).unwrap();
    for option in ["--baseline", "--write-baseline"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(f.0.join("sub"))
            .args([
                "check",
                "--config",
                "../omnicaliber.json",
                option,
                "out.json",
                "b.py",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(text(&output).contains("checkout root"), "{}", text(&output));
    }
}

#[test]
fn referrers_keep_their_format_and_cannot_be_baseline_outputs() {
    let f = Fixture::new("incoming-format", SYNC);
    let source = "# omnicaliber-sync: b.json#B\nA = 1\n";
    f.write("a.py", source);
    f.write("b.json", r#"{"B":2}"#);
    fs::write(f.0.join("binary.bin"), [0xff]).unwrap();
    let run = f.check(&["--format", "json"], &["b.json"]);
    assert_eq!(run.status.code(), Some(1), "{}", text(&run));
    let output = f.check(&["--write-baseline", "a.py"], &["b.json"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read_to_string(f.0.join("a.py")).unwrap(), source);
}

#[test]
fn unordered_mismatches_show_each_sequence_in_source_order() {
    let f = Fixture::new("unordered-message", SYNC);
    f.write(
        "x.ts",
        "// omnicaliber-sync: unordered settings.py#PARAMS\nconst PARAMS = [30, 5, 15] as const;\n",
    );
    f.write("settings.py", "PARAMS = (5, 20, 30)\n");
    for path in ["x.ts", "settings.py"] {
        let output = f.check(&[], &[path]);
        let diagnostics = text(&output);
        assert!(
            diagnostics.contains("`x.ts#PARAMS` = [30, 5, 15], `settings.py#PARAMS` = [5, 20, 30]"),
            "{path}: {diagnostics}"
        );
    }
}

#[test]
fn sequence_differences_name_both_ends_of_the_link() {
    let f = Fixture::new("sequence-differences", SYNC);
    for (option, local, target, expected) in [
        (
            "unordered ",
            "['utm_source', 'gclid', 'ref']",
            "['ref', 'utm_source']",
            r#""gclid" appears in `params.ts#KEYS` and is missing from `settings.py#PARAMS`"#,
        ),
        (
            "unordered ",
            "[1, 1, '1']",
            "['1', '1', True]",
            r#"Count of "1": 1 in `params.ts#KEYS`, 2 in `settings.py#PARAMS`. Count of 1: 2 in `params.ts#KEYS`, 0 in `settings.py#PARAMS`. true appears in `settings.py#PARAMS` and is missing from `params.ts#KEYS`"#,
        ),
        (
            "",
            "[1, 'x', 2]",
            "[1, 2, 'x']",
            r#"First difference at index 1: `params.ts#KEYS` has "x", `settings.py#PARAMS` has 2 (same values in a different order)"#,
        ),
        (
            "",
            "[1]",
            "[1, None]",
            "First difference at index 1: `params.ts#KEYS` ends here, `settings.py#PARAMS` has null",
        ),
        (
            "",
            "[true]",
            "[]",
            "First difference at index 0: `params.ts#KEYS` has true, `settings.py#PARAMS` ends here",
        ),
        (
            "unordered ",
            "[1,2,3,4,5,6]",
            "[]",
            "2 more differing values omitted",
        ),
    ] {
        f.write(
            "params.ts",
            &format!(
                "// omnicaliber-sync: {option}settings.py#PARAMS\nconst KEYS = {local} as const;\n"
            ),
        );
        f.write("settings.py", &format!("PARAMS = {target}\n"));
        for path in ["params.ts", "settings.py"] {
            let report = f.json(&[path]);
            let source = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["path"] == "params.ts")
                .unwrap();
            let message = source["findings"][0]["message"].as_str().unwrap();
            assert!(message.contains(expected), "{path}: {message}");
        }
    }
}

#[test]
fn synced_sequences_keep_types_and_multiplicity() {
    let f = Fixture::new("sequences", SYNC);
    for (option, typescript, python, outcome) in [
        ("", "['a', 'b']", "('a', 'b')", "equal"),
        ("", "['a', 'b']", "['b', 'a']", "value-mismatch"),
        ("unordered ", "['a', 'b']", "['b', 'a']", "equal"),
        ("unordered ", "['a', 'b']", "['a']", "value-mismatch"),
        (
            "unordered ",
            "['a', 'b']",
            "['a','b','b']",
            "value-mismatch",
        ),
        ("unordered ", "['a', 'b']", "['a', *more]", "not-literal"),
        ("", "['a', 'b']", "['a', 1]", "value-mismatch"),
        ("unordered ", "['a','b','a']", "('b','a','a')", "equal"),
        (
            "unordered ",
            "['a','b','a']",
            "('b','a','b')",
            "value-mismatch",
        ),
        ("", "[]", "()", "equal"),
        ("", "[1]", "['1']", "value-mismatch"),
        ("", "[1, true, null]", "[1.0, True, None]", "equal"),
        ("", "['a', ...rest]", "['a']", "not-literal"),
        ("", "['a', , 'b']", "['a','b']", "not-literal"),
    ] {
        f.write(
            "a.ts",
            &format!(
                "// omnicaliber-sync: {option}b.py#CHANNELS\nconst ADMIN = {typescript} as const;\n"
            ),
        );
        f.write("b.py", &format!("CHANNELS = {python}\n"));
        for paths in [&["a.ts", "b.py"][..], &["b.py"][..]] {
            let report = f.json(paths);
            let source = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["path"] == "a.ts")
                .unwrap();
            if outcome == "not-literal" {
                let finding = &source["findings"][0];
                assert_eq!(finding["finding_code"], "not-literal");
                assert!(
                    !finding["message"]
                        .as_str()
                        .unwrap()
                        .contains("missing from")
                );
            }
            assert_eq!(source["value_checks"][0]["outcome"], outcome, "{report}");
            assert_eq!(
                source["findings"].as_array().unwrap().len(),
                usize::from(outcome != "equal")
            );
        }
    }
}

#[test]
fn synced_entries_use_static_keys_and_original_locations() {
    let f = Fixture::new("entries", SYNC);
    f.write(
        "a.py",
        r#"# omnicaliber-sync: .DEFAULT_VERSION  ->  b.ts#MOCK_CONTROL_ROOM.inner.a\.b\\c
REST_FRAMEWORK = {"DEFAULT_VERSION": ("v" # prefix
    "1")}
"#,
    );
    for (object, outcome) in [
        (r"{'a.b\\c': 'v1'}", "equal"),
        (r"{'a.b\\c': 'v2'}", "value-mismatch"),
        (r"{'a.b\\c': 'v1','a.b\\c': 'v1'}", "ambiguous-name"),
        ("{}", "missing-name"),
        (r"{'a.b\\c': 'v1', ...other}", "not-literal"),
        ("{[key]: 'v1'}", "not-literal"),
        (r"{'a.b\\c': getVersion()}", "not-literal"),
    ] {
        let target = format!("const MOCK_CONTROL_ROOM = {{inner:\n  {object}}} as const;\n");
        f.write("b.ts", &target);
        for paths in [&["a.py", "b.ts"][..], &["b.ts"][..]] {
            let report = f.json(paths);
            let source = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["path"] == "a.py")
                .unwrap();
            assert_eq!(source["value_checks"][0]["outcome"], outcome, "{report}");
            if outcome == "value-mismatch" {
                let location = &source["findings"][0]["related"][1]["CrossArtifact"];
                assert_eq!(location["artifact"]["path"], "b.ts");
                let range: std::ops::Range<usize> =
                    serde_json::from_value(location["anchor"].clone()).unwrap();
                assert_eq!(&target[range], "'v2'");
            }
        }
    }
}

#[test]
fn incoming_dictionary_checks_preserve_unknown_inputs() {
    let f = Fixture::new("unknown-entries", SYNC);
    f.write(
        "a.ts",
        "// omnicaliber-sync: b.py#REST_FRAMEWORK.DEFAULT_VERSION\nconst VERSION = 'v1';\n",
    );
    for (mapping, outcome) in [
        ("{'DEFAULT_VERSION': ('v' '1'), 'other': call()}", "equal"),
        ("{'DEFAULT_VERSION': 'v1', **extra}", "not-literal"),
        ("{name: 'v1'}", "not-literal"),
        (
            "{'DEFAULT_VERSION': 'v1', 'DEFAULT_VERSION': 'v1'}",
            "ambiguous-name",
        ),
        ("{'DEFAULT_VERSION': re.compile('v1')}", "not-literal"),
        ("{'DEFAULT_VERSION': 16 * 1024}", "not-literal"),
        ("{'DEFAULT_VERSION': 'v1'}\nbroken = (", "failed"),
    ] {
        f.write("b.py", &format!("REST_FRAMEWORK = {mapping}\n"));
        let report = f.json(&["b.py"]);
        let source = report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "a.ts")
            .unwrap();
        assert_eq!(source["value_checks"][0]["outcome"], outcome, "{report}");
    }
}

#[test]
fn bad_key_escapes_are_malformed_even_on_scalars() {
    let f = Fixture::new("bad-key", SYNC);
    f.write(
        "a.ts",
        "// omnicaliber-sync: .bad\\q -> b.py#B\nconst A = 1;\n",
    );
    f.write("b.py", "B = 1\n");
    let report = f.json(&["a.ts"]);
    assert_eq!(
        report["artifacts"][0]["value_checks"][0]["outcome"], "malformed",
        "{report}"
    );
}

#[test]
fn local_constants_and_sets_work_from_either_side() {
    let f = Fixture::new("constant-sets", SYNC);
    for (prefix, expression, target, outcome) in [
        ("const TOKEN = 'a';", "[TOKEN, 'b']", "{'b', 'a'}", "equal"),
        ("const TOKEN = 'a';", "TOKEN", "'a'", "equal"),
        (
            "const TOKEN = 'a';",
            "new Set([TOKEN, 'b', TOKEN])",
            "['b', 'a']",
            "equal",
        ),
        (
            "const TOKEN = 'a';",
            "new Set([TOKEN])",
            "['a', 'a']",
            "value-mismatch",
        ),
        (
            "const TOKEN = 'a';",
            "new Set([TOKEN])",
            "['b']",
            "value-mismatch",
        ),
        (
            "const TOKEN = 'a'; TOKEN = 'b';",
            "[TOKEN]",
            "['a']",
            "not-literal",
        ),
        (
            "const TOKEN = 'a'; function f(TOKEN: string) {}",
            "[TOKEN]",
            "['a']",
            "not-literal",
        ),
        (
            "const TOKEN = 'a'; const TOKEN = 'a';",
            "[TOKEN]",
            "['a']",
            "not-literal",
        ),
        (
            "(Set as any) = custom;",
            "new Set([1])",
            "[1]",
            "not-literal",
        ),
        (
            "const TOKEN = 'a'; obj.TOKEN = 'b';",
            "[TOKEN]",
            "['a']",
            "equal",
        ),
        ("Set = custom;", "new Set([1])", "[1]", "not-literal"),
        ("let TOKEN = 'a';", "[TOKEN]", "['a']", "not-literal"),
        ("const TOKEN = read();", "[TOKEN]", "['a']", "not-literal"),
        (
            "import {Set} from 'x';",
            "new Set([1])",
            "[1]",
            "not-literal",
        ),
        ("", "new Set([...items])", "[1]", "not-literal"),
        ("", "new Set([1])", "{status.OK}", "not-literal"),
        ("", "[1]", "frozenset({1})", "not-literal"),
        ("", "[1]", "16 * 1024", "not-literal"),
    ] {
        let source =
            format!("{prefix}\n// omnicaliber-sync: b.py#CHANNELS\nconst ADMIN = {expression};\n");
        f.write("a.ts", &source);
        let python = format!("CHANNELS = {target}\n");
        f.write("b.py", &python);
        for paths in [&["a.ts", "b.py"][..], &["b.py"][..]] {
            let report = f.json(paths);
            let artifact = report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["path"] == "a.ts")
                .unwrap();
            assert_eq!(
                artifact["value_checks"][0]["outcome"], outcome,
                "{source} {python} {report}"
            );
            if outcome == "value-mismatch" {
                let locations = &artifact["findings"][0]["related"];
                let local: std::ops::Range<usize> =
                    serde_json::from_value(locations[0]["SameArtifact"].clone()).unwrap();
                let remote: std::ops::Range<usize> =
                    serde_json::from_value(locations[1]["CrossArtifact"]["anchor"].clone())
                        .unwrap();
                assert_eq!(&source[local], expression);
                assert_eq!(&python[remote], target);
            }
        }
    }
}

#[test]
fn editing_only_the_target_constant_rechecks_the_incoming_set() {
    let f = Fixture::new("incoming-constant", SYNC);
    f.write(
        "a.py",
        "# omnicaliber-sync: b.ts#RETRY\nRETRY = [425, 408]\n",
    );
    for (constant, outcome) in [
        ("408", "equal"),
        ("409", "value-mismatch"),
        ("read()", "not-literal"),
    ] {
        f.write(
            "b.ts",
            &format!("const TIMEOUT = {constant};\nconst RETRY = new Set([TIMEOUT, 425]);\n"),
        );
        let report = f.json(&["b.ts"]);
        let artifact = report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "a.py")
            .unwrap();
        assert_eq!(artifact["value_checks"][0]["outcome"], outcome, "{report}");
    }
}

#[test]
fn duplicate_drift_distinguishes_set_members_from_array_items() {
    let f = Fixture::new("set-message", SYNC);
    f.write("a.ts", "// omnicaliber-sync: b.ts#B\nconst A = [1, 1];\n");
    f.write("b.ts", "const B = new Set([1, 1]);\n");
    for path in ["a.ts", "b.ts"] {
        let diagnostics = text(&f.check(&[], &[path]));
        assert!(
            diagnostics.contains("[1, 1], `b.ts#B` = set [1, 1]"),
            "{diagnostics}"
        );
    }
}

fn names_fixture(
    name: &str,
    left: serde_json::Value,
    right: serde_json::Value,
    relation: &str,
) -> Fixture {
    let mut pair = serde_json::json!({"relation":relation});
    pair["left"] = left;
    pair["right"] = right;
    Fixture::new(
        name,
        &format!(r#""omnicaliber/name-sets": {{"options":{{"comparisons":[{pair}]}}}}"#),
    )
}

fn registry() -> serde_json::Value {
    serde_json::json!({"file":"rules.ts","select":{"keys":"RULES"}})
}

fn docs(path: &str) -> serde_json::Value {
    serde_json::json!({"file":path,"select":{"section":"Supported rules","pattern":"`([^`]+)`"}})
}

fn names_in(path: &str) -> serde_json::Value {
    serde_json::json!({"file":path,"select":{"pattern":"(alpha|beta)"}})
}

#[test]
fn name_sets_discover_exact_pairs_and_account_for_partial_runs() {
    use serde_json::json;
    let id = "omnicaliber/name-sets";
    let f = Fixture::new("dotfile-pair", "");
    f.git(&["init", "-q"]);
    f.write(".nvmrc", "24\n");
    f.write(".tool-versions", "nodejs 25\n");
    fs::write(f.0.join(".private"), [0xff]).unwrap();
    let pair = json!({
        "left":{"file":".nvmrc","select":{"pattern":"([0-9]+)"},"require_match":true},
        "relation":"equal",
        "right":{"file":".tool-versions","select":{"pattern":"nodejs ([0-9]+)"},"require_match":true}
    });
    let mut config = json!({"rules":{(id):{"options":{"comparisons":[pair]}}}});
    let write_config = |config: &serde_json::Value| {
        f.write("omnicaliber.json", &config.to_string());
    };
    let mismatch = || {
        let out = f.check(&[], &["."]);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        for message in [
            r#""24" is missing from .tool-versions"#,
            r#""25" is missing from .nvmrc"#,
        ] {
            assert_eq!(log.matches(message).count(), 1, "{log}");
        }
    };
    write_config(&config);
    f.git(&["add", ".nvmrc", ".tool-versions", "omnicaliber.json"]);
    mismatch();
    f.write("nested/placeholder", "");
    let parent = f.check(&[], &["nested/.."]);
    assert_eq!(parent.status.code(), Some(1), "{}", text(&parent));
    f.write("a.md", "alpha");
    f.write("b.md", "alpha");
    config["rules"][id]["options"]["comparisons"]
        .as_array_mut()
        .unwrap()
        .push(json!({"left":names_in("a.md"),"relation":"equal","right":names_in("b.md")}));
    write_config(&config);
    mismatch();
    let args = ["--rule-coverage", "--error-on", "missing-comparison-file"];
    let full = f.json_with(&args, &["."]);
    assert!(
        full["rule_coverage"][id]
            .get("unstarted_comparisons")
            .is_none(),
        "{full}"
    );
    let staged = f.check(&["--pre-commit"], &["a.md"]);
    assert!(staged.status.success(), "{}", text(&staged));
    let strict = ["--error-on=unstarted-comparison"];
    let out = f.check(&strict, &["a.md"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(text(&out).contains("comparisons[0]") && text(&out).contains(".nvmrc"));
    let partial = f.json_with(&["--rule-coverage"], &["a.md"]);
    assert_eq!(
        partial["rule_coverage"][id]["status"], "partial",
        "{partial}"
    );
    let out = f.check(&strict, &["a.md", ".nvmrc"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    f.write("b.md", "beta");
    let out = f.check(&strict, &["a.md"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(text(&out).contains("missing from b.md"), "{}", text(&out));
    f.write("b.md", "alpha");
    f.write(".gitignore", ".nvmrc\n");
    let out = f.check(&args, &["."]);
    let log = text(&out);
    assert!(out.status.success(), "{log}");
    assert!(
        log.contains("unstarted comparisons: 1")
            && log.contains("Comparison 0 (unstarted,")
            && log.contains(".nvmrc")
            && log.contains(".tool-versions"),
        "{log}"
    );
    assert!(
        log.contains("Comparison 1 (completed,")
            && log.contains("Paths outside all comparison patterns: 1"),
        "{log}"
    );
    f.write(".gitignore", "");
    config["exclude"] = json!([".tool-versions"]);
    write_config(&config);
    let report = f.json_with(&args, &["."]);
    let row = &report["rule_coverage"][id];
    let missed = &row["unstarted_comparisons"];
    assert_eq!(missed.as_array().unwrap().len(), 1, "{report}");
    assert_eq!(missed[0]["index"], 0);
    assert_eq!(missed[0]["left"], ".nvmrc");
    assert_eq!(missed[0]["right"], ".tool-versions");
    assert_eq!(row["empty"], 1);
    assert_eq!(row["target_selections"].as_array().unwrap().len(), 2);
}

#[test]
fn required_text_pairs_distinguish_deletions_from_filtered_paths() {
    let f = Fixture::new("required-dotfiles", "");
    f.git(&["init", "-q"]);
    let id = "omnicaliber/name-sets";
    let mut config = serde_json::json!({"rules":{(id):{"options":{"comparisons":[{
        "left":{"file":".nvmrc","select":{"pattern":"([0-9]+)"},"require_match":true},
        "relation":"equal",
        "right":{"file":".tool-versions","select":{"pattern":"nodejs ([0-9]+)"},"require_match":true}
    }]}}}});
    f.write("omnicaliber.json", &config.to_string());
    f.write("docs/other.md", "ok");
    for paths in [&["docs"][..], &["docs/other.md"]] {
        let out = f.check(&[], paths);
        assert!(out.status.success(), "{}", text(&out));
    }
    for (left, right) in [(false, false), (true, false), (false, true), (true, true)] {
        for (path, present, value) in [
            (".nvmrc", left, "24"),
            (".tool-versions", right, "nodejs 24"),
        ] {
            if present {
                f.write(path, value);
            } else if f.0.join(path).exists() {
                fs::remove_file(f.0.join(path)).unwrap();
            }
        }
        let out = f.check(&[], &["."]);
        let log = text(&out);
        assert_eq!(
            out.status.code(),
            Some(if left && right { 0 } else { 2 }),
            "{log}"
        );
        for (side, path, present) in [("left", ".nvmrc", left), ("right", ".tool-versions", right)]
        {
            if !present {
                assert!(
                    log.contains(&format!("comparisons[0].{side}.file")) && log.contains(path),
                    "{log}"
                );
            }
        }
    }
    for value in ["", "invalid"] {
        f.write(".nvmrc", value);
        let out = f.check(&["--error-on=unstarted-comparison"], &["."]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(text(&out).contains("require_match") && !text(&out).contains("never started"));
    }
    fs::remove_file(f.0.join(".nvmrc")).unwrap();
    f.write(".gitignore", ".nvmrc");
    assert!(f.check(&[], &["."]).status.success());
    assert_eq!(f.check(&["--no-ignore"], &["."]).status.code(), Some(2));
    f.write(".gitignore", "");
    config["exclude"] = serde_json::json!([".nvmrc"]);
    f.write("omnicaliber.json", &config.to_string());
    assert!(f.check(&[], &["."]).status.success());
}

#[test]
fn name_sets_do_not_open_excluded_peers_through_shared_dotfiles() {
    use serde_json::json;
    let id = "omnicaliber/name-sets";
    let f = Fixture::new("shared-dotfile", "");
    let pair = |a, b| json!({"left":names_in(a),"relation":"equal","right":names_in(b)});
    let mut config = json!({
        "exclude":[".private","private.txt"],
        "rules":{(id):{"options":{"comparisons":[pair(".a",".b"),pair(".a",".private")]}}}
    });
    f.write("omnicaliber.json", &config.to_string());
    f.write(".a", "alpha");
    f.write(".b", "beta");
    fs::write(f.0.join(".private"), [0xff]).unwrap();
    let out = f.check(&["--rule-coverage"], &["."]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("Comparison 0 (completed,") && log.contains("Comparison 1 (unstarted,"),
        "{log}"
    );
    config["rules"][id]["options"]["comparisons"]
        .as_array_mut()
        .unwrap()
        .push(pair(".b", "private.txt"));
    fs::write(f.0.join("private.txt"), [0xff]).unwrap();
    f.write("omnicaliber.json", &config.to_string());
    let out = f.check(&[], &["."]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(
        text(&out).contains("cannot start name-sets comparison"),
        "{}",
        text(&out)
    );
}

#[test]
fn name_sets_use_the_same_directory_pairs_in_focused_override_audits() {
    use serde_json::json;
    let f = Fixture::new("dotfile-override", "");
    f.write("omnicaliber.json", &json!({
        "overrides":[{"files":[".a"],"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[
            {"left":names_in(".a"),"relation":"equal","right":names_in(".b")}
        ]}}}}]
    }).to_string());
    f.write(".a", "alpha");
    f.write(".b", "beta");
    f.write("README.md", "alpha");
    let args = ["--error-on=unmatched-override"];
    let full = f.check(&args, &["."]);
    assert_eq!(full.status.code(), Some(1), "{}", text(&full));
    let focused = f.check(&args, &["README.md"]);
    assert!(focused.status.success(), "{}", text(&focused));
}

#[test]
fn strict_comparisons_cover_declarations_even_without_selected_members() {
    use serde_json::json;
    let f = Fixture::new("strict-comparisons", "");
    let id = "omnicaliber/name-sets";
    let rules = |left, right| {
        json!({(id):{"options":{"comparisons":[{
            "left":names_in(left),"relation":"equal","right":names_in(right)
        }]}}})
    };
    let mut config = json!({
        "rules":rules("a.md","b.md"),
        "overrides":[{"files":["c.md","d.md"],"rules":rules("c.md","d.md")}]
    });
    config["rules"]["omnicaliber/sync"] = json!({});
    config["overrides"][0]["rules"][id]["options"]["comparisons"][0]["left"]["require_match"] =
        json!(true);
    let save = |config: &serde_json::Value| f.write("omnicaliber.json", &config.to_string());
    save(&config);
    for path in ["a.md", "b.md", "c.md", "d.md"] {
        f.write(path, "alpha");
    }
    let strict = "--error-on=unstarted-comparison";
    let full = || f.check(&[strict, "--rule-coverage"], &["."]);
    let expect_gap = |out: Output| {
        let log = text(&out);
        assert_eq!(out.status.code(), Some(2), "{log}");
        assert!(
            log.contains("never started") && log.contains("c.md") && log.contains("d.md"),
            "{log}"
        );
    };
    let out = full();
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        f.check(&["--pre-commit", "--force-exclude"], &["a.md"])
            .status
            .success()
    );
    expect_gap(f.check(&[strict], &["a.md"]));
    let focused = ["--rule", "omnicaliber/sync"];
    assert!(f.check(&focused, &["."]).status.success());
    expect_gap(f.check(&[strict, focused[0], focused[1]], &["."]));

    config["exclude"] = json!(["c.md", "d.md"]);
    save(&config);
    expect_gap(full());
    config["exclude"] = json!([]);
    config["overrides"][0]["rules"][id]["enabled"] = json!(false);
    save(&config);
    expect_gap(full());
    fs::rename(f.0.join("d.md"), f.0.join("renamed.md")).unwrap();
    let paths_only = f.check(&["--error-on=missing-comparison-file"], &["."]);
    assert!(paths_only.status.success(), "{}", text(&paths_only));
    f.write("b.md", "beta");
    let report = f.json_with(&[strict, "--rule-coverage"], &["."]);
    assert_eq!(report["command"]["outcome"], "failed", "{report}");
    let notes = report["command"]["notifications"].to_string();
    assert!(
        notes.contains("overrides[0].omnicaliber/name-sets comparisons[0].right.file"),
        "{report}"
    );
    assert!(notes.contains("Check exclusions and overrides"), "{report}");
    let row = &report["rule_coverage"][id];
    assert_eq!(row["status"], "partial", "{report}");
    assert_eq!(row["unstarted_comparisons"][0]["left"], "c.md");
    assert!(
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["findings"][0]["rule_id"] == id),
        "{report}"
    );

    fs::rename(f.0.join("renamed.md"), f.0.join("d.md")).unwrap();
    config["overrides"][0]["rules"][id]["enabled"] = json!(true);
    save(&config);
    assert_eq!(full().status.code(), Some(1));
    f.write("c.md", "nothing");
    let out = full();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(
        text(&out).contains("require_match selected 0 names")
            && !text(&out).contains("never started")
    );
    f.write("b.md", "alpha");
    f.write("c.md", "alpha");
    fs::rename(f.0.join("d.md"), f.0.join("renamed.md")).unwrap();
    let out = full();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(
        text(&out).contains("right.file") && text(&out).contains("d.md"),
        "{}",
        text(&out)
    );
    fs::rename(f.0.join("renamed.md"), f.0.join("d.md")).unwrap();
    f.git(&["init", "-q"]);
    f.commit("both pairs agree");
    f.git(&["rm", "-q", "c.md", "d.md"]);
    f.git(&["diff", "--cached", "--quiet", "--diff-filter=ACMRT"]);
    expect_gap(full());
}

#[test]
fn name_sets_distinguish_overrides_with_the_same_comparison_index() {
    use serde_json::json;
    let id = "omnicaliber/name-sets";
    let f = Fixture::new("coverage-override", "");
    let rules = |a, b| {
        json!({(id):{"options":{"comparisons":[
            {"left":names_in(a),"relation":"equal","right":names_in(b)}
        ]}}})
    };
    f.write(
        "omnicaliber.json",
        &json!({
            "rules":rules(".first", ".second"),
            "overrides":[{"files":["a.md"],"rules":rules("a.md", "b.md")}]
        })
        .to_string(),
    );
    for path in ["a.md", "b.md", "other.md"] {
        f.write(path, "nothing");
    }
    let report = f.json_with(&["--rule-coverage"], &["a.md", "other.md"]);
    let row = &report["rule_coverage"][id];
    let missed = &row["unstarted_comparisons"][0];
    let started = &row["target_selections"][0];
    assert_eq!(missed["index"], 0, "{report}");
    assert_eq!(missed["left"], ".first");
    assert_ne!(missed["configuration"], started["configuration"]);
    assert_eq!(started["selected"], 0, "{report}");
}

#[test]
fn name_sets_coverage_counts_only_files_that_trigger_comparisons() {
    let f = names_fixture("coverage", names_in("a.md"), names_in("b.md"), "equal");
    f.git(&["init", "-q"]);
    f.write("a.md", "alpha");
    f.write("b.md", "beta");
    f.write("other.md", "other");
    let id = "omnicaliber/name-sets";
    let args = [
        "--rule",
        id,
        "--rule-coverage",
        "--error-on",
        "missing-comparison-file",
    ];
    let out = f.check(&args, &["other.md"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("omnicaliber/name-sets: unstarted")
            && text(&out).contains("Paths outside all comparison patterns: 1")
            && text(&out).contains("No comparison ran"),
        "{}",
        text(&out)
    );

    let out = f.check(&["--rule", id, "--save-run", "saved.json"], &["other.md"]);
    assert!(out.status.success(), "{}", text(&out));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(f.0.join("saved.json")).unwrap()).unwrap();
    let row = &saved["rule_coverage"][id];
    assert_eq!(row["status"], "unstarted", "{saved}");
    assert_eq!(row["completed"], 0);
    assert_eq!(row["empty"], 1);

    let mixed = f.json_with(&args, &["other.md", "a.md"]);
    let row = &mixed["rule_coverage"][id];
    assert_eq!(row["status"], "checked", "{mixed}");
    assert_eq!(row["completed"], 1);
    assert_eq!(row["empty"], 1);
    let findings: Vec<_> = mixed["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| file["findings"].as_array().unwrap())
        .collect();
    assert_eq!(findings.len(), 2, "{mixed}");
    for name in ["alpha", "beta"] {
        assert!(
            findings
                .iter()
                .any(|finding| finding["message"].as_str().unwrap().contains(name)),
            "{mixed}"
        );
    }
}

#[test]
fn name_sets_clean_case_requires_a_comparison_even_when_both_sets_are_empty() {
    let f = names_fixture("clean", names_in("a.md"), names_in("b.md"), "equal");
    f.git(&["init", "-q"]);
    f.write("a.md", "other");
    f.write("b.md", "other");
    let run = |path: &str| {
        let suite = serde_json::json!({"config":"omnicaliber.json","cases":[{
            "name":"clean","path":path,"text":"other",
            "expect":[{"rule":"omnicaliber/name-sets","lines":[]}]
        }]});
        f.write("suite.json", &suite.to_string());
        f.invoke(&["test", "suite.json"])
    };
    let unrelated = run("other.md");
    assert_eq!(unrelated.status.code(), Some(1), "{}", text(&unrelated));
    assert!(
        text(&unrelated).contains("no confirmed targets (no comparisons for this path)"),
        "{}",
        text(&unrelated)
    );
    for member in ["a.md", "b.md"] {
        let out = run(member);
        assert!(out.status.success(), "{}", text(&out));
    }
}

#[test]
fn name_sets_audit_catches_a_rename_outside_selected_comparisons() {
    let f = names_fixture("rename", registry(), names_in("docs/names.md"), "equal");
    f.git(&["init", "-q"]);
    f.write("rules.ts", "const RULES = {alpha: true};");
    f.write("docs/names.md", "alpha");
    let audit = ["--error-on", "missing-comparison-file"];
    assert!(f.check(&audit, &["docs"]).status.success());
    fs::rename(f.0.join("docs/names.md"), f.0.join("docs/renamed.md")).unwrap();
    f.write("docs/renamed.md", "alpha beta");
    let focused = ["docs/renamed.md"];
    assert!(f.check(&[], &focused).status.success());
    assert!(
        f.check(&["--error-on", "unmatched-override"], &focused)
            .status
            .success()
    );
    assert_eq!(f.check(&[], &["rules.ts"]).status.code(), Some(2));
    for inputs in [&["docs"][..], &focused] {
        let out = f.check(&audit, inputs);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(2), "{log}");
        assert!(
            log.contains("omnicaliber/name-sets comparisons[0].right.file"),
            "{log}"
        );
        assert!(log.contains("docs/names.md"), "{log}");
    }
    // A second pair still reports its findings.
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(f.0.join("omnicaliber.json")).unwrap()).unwrap();
    config["rules"]["omnicaliber/name-sets"]["options"]["comparisons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "left":registry(),"right":names_in("docs/renamed.md"),"relation":"equal"
        }));
    f.write("omnicaliber.json", &config.to_string());
    let report = f.json_with(&audit, &["docs"]);
    assert_eq!(report["command"]["outcome"], "failed", "{report}");
    assert!(
        report["command"]["notifications"]
            .to_string()
            .contains("docs/names.md")
    );
    assert_eq!(report["artifacts"].as_array().unwrap().len(), 1);
    let finding = &report["artifacts"][0]["findings"][0];
    assert_eq!(finding["rule_id"], "omnicaliber/name-sets", "{report}");
    assert!(finding["message"].as_str().unwrap().contains("beta"));
}

#[test]
fn name_sets_audit_requires_exact_path_spelling() {
    let f = names_fixture("audit-case", registry(), names_in("docs/names.md"), "equal");
    f.write("rules.ts", "const RULES = {alpha: true};");
    f.write("docs/names.md", "alpha");
    fs::rename(f.0.join("docs/names.md"), f.0.join("docs/Names.md")).unwrap();
    let out = f.check(&["--error-on=missing-comparison-file"], &["docs"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(log.contains("docs/names.md"), "{log}");
}

#[test]
fn name_sets_audit_observes_options_on_either_member() {
    let f = names_fixture("audit-override", registry(), names_in("old.md"), "equal");
    f.write("other.md", "alpha");
    f.write("rules.ts", "const RULES = {alpha: true};");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(f.0.join("omnicaliber.json")).unwrap()).unwrap();
    config["overrides"] = serde_json::json!([
        {"files":["old.md"],"rules":{"omnicaliber/name-sets":{"enabled":false}}},
        {"files":["rules.ts"],"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[
            {"left":registry(),"right":names_in("new.md"),"relation":"equal"}
        ]}}}}
    ]);
    f.write("omnicaliber.json", &config.to_string());
    let audit = ["--error-on=missing-comparison-file"];
    let out = f.check(&audit, &["other.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(
        log.contains("overrides[1]") && log.contains("new.md"),
        "{log}"
    );
    assert!(!log.contains("old.md"), "{log}");
    f.write("new.md", "beta");
    assert!(f.check(&audit, &["other.md"]).status.success());
}

#[test]
fn name_sets_catch_deletions_from_either_member() {
    let files = ["r.ts", "r.md"];
    let f = names_fixture("deletion", names_in(files[0]), names_in(files[1]), "equal");
    f.git(&["init", "-q"]);
    f.write("other.md", "alpha");
    for (missing, survivor) in [(files[0], files[1]), (files[1], files[0])] {
        f.write(files[0], r#"const names = ["alpha", "beta"]"#);
        f.write(files[1], "alpha beta");
        let hook = ["--pre-commit", "--force-exclude"];
        assert!(f.check(&hook, &[missing]).status.success());
        f.write(
            missing,
            if missing == "r.ts" {
                r#"const names = ["alpha"]"#
            } else {
                "alpha"
            },
        );
        for args in [&[][..], &hook] {
            for paths in [&[missing][..], &[survivor], &files, &[survivor, missing]] {
                let out = f.check(args, paths);
                let log = text(&out);
                assert_eq!(out.status.code(), Some(1), "{log}");
                assert_eq!(
                    log.matches(&format!(r#""beta" is missing from {missing}"#))
                        .count(),
                    1,
                    "{log}"
                );
                assert!(log.contains(survivor), "{log}");
            }
        }
        let report = f.json(&[missing]);
        let finding = &report["artifacts"][0]["findings"][0];
        let primary = &finding["fragments"][0];
        assert_eq!(primary["path"], survivor, "{report}");
        assert_eq!(
            finding["related"][0]["CrossArtifact"]["artifact"]["path"], missing,
            "{report}"
        );
        let source = fs::read_to_string(f.0.join(survivor)).unwrap();
        let start = source.find("beta").unwrap();
        assert_eq!(
            primary["span"],
            serde_json::json!({"start":start,"end":start+4}),
            "{report}"
        );
        assert!(f.check(&hook, &["other.md"]).status.success());
        fs::write(f.0.join(survivor), [0xff]).unwrap();
        assert_eq!(f.check(&hook, &[missing]).status.code(), Some(2));
    }
}

#[test]
fn name_sets_use_the_surviving_occurrence_for_suppressions_and_paths() {
    let f = names_fixture("peer", names_in("r.ts"), names_in("r.md"), "equal");
    f.write("r.ts", "const names = [];");
    f.write(
        "r.md",
        "<!-- omnicaliber-disable-next-line omnicaliber/name-sets: example -->\nbeta\n",
    );
    assert!(f.check(&[], &["r.ts"]).status.success());
    f.write("r.md", "alpha\nbeta\n");
    f.write("sub/empty.md", "");
    for paths in [&["r.ts"][..], &["r.ts", "sub/../r.md"]] {
        let out = f.check(&[], paths);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        assert_eq!(log.matches("is missing from r.ts").count(), 2, "{log}");
        assert!(log.contains("r.md:2:1"), "{log}");
    }
}

#[test]
fn name_sets_honor_embedded_peer_suppressions() {
    let f = names_fixture("embedded", names_in("r.py"), names_in("r.md"), "equal");
    f.write(
        "r.py",
        "# <!-- omnicaliber-disable-next-line omnicaliber/name-sets: example -->\nbeta = 1\n",
    );
    f.write("r.md", "");
    for paths in [&["r.md"][..], &["r.py", "r.md"]] {
        let out = f.check(&[], paths);
        assert!(out.status.success(), "{}", text(&out));
    }
}

#[test]
fn name_sets_check_json_on_either_side_without_comment_directives() {
    for (left, right) in [("r.json", "r.md"), ("r.md", "r.json")] {
        let f = names_fixture("json-names", names_in(left), names_in(right), "equal");
        f.write("r.json", r#"["alpha","beta"]"#);
        let missing = f.check(&[], &["r.json"]);
        let log = text(&missing);
        assert_eq!(missing.status.code(), Some(2), "{log}");
        assert!(
            log.contains("r.md") && log.contains("file does not exist"),
            "{log}"
        );

        f.write("r.md", "alpha");
        for files in [&["r.json"][..], &["r.md", "r.json"]] {
            let out = f.check(&[], files);
            let log = text(&out);
            assert_eq!(out.status.code(), Some(1), "{log}");
            assert!(
                log.contains("r.json:1:11:") && log.contains(r#""beta" is missing from r.md"#),
                "{log}"
            );
        }
        f.write(
            "r.json",
            r#"["alpha", "<!-- omnicaliber-disable-next-line omnicaliber/name-sets -->",
"beta"]"#,
        );
        let out = f.check(&[], &["r.json"]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out));
        f.write("r.md", "beta alpha");
        let out = f.check(&[], &["r.json", "r.md"]);
        assert!(out.status.success(), "{}", text(&out));
    }
}

#[test]
fn name_sets_use_the_json_reader_for_jsonld() {
    let f = names_fixture(
        "jsonld-names",
        names_in("r.jsonld"),
        names_in("r.md"),
        "equal",
    );
    f.write("r.jsonld", r#"["alpha","beta"]"#);
    f.write("r.md", "alpha");
    let out = f.check(&[], &["r.jsonld", "r.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("r.jsonld:1:11:") && log.contains("beta"),
        "{log}"
    );
}

#[test]
fn name_sets_leave_unrelated_structured_files_empty() {
    let f = Fixture::new(
        "unrelated-records",
        r#"
        "omnicaliber/json-schema": {"options":{"schema":{}}},
        "omnicaliber/name-sets": {"options":{"comparisons":[{
            "left":{"file":".env.example","select":{"pattern":"(?m)^([A-Z_]+)="},"require_match":true},
            "relation":"equal",
            "right":{"file":"config.ts","select":{"keys":"CONFIG"}}
        }]}}"#,
    );
    f.git(&["init", "-q"]);
    f.write(".env.example", "HOST=x\nPORT=1\n");
    f.write("config.ts", "const CONFIG = {HOST: true, PORT: true};");
    f.write("tsconfig.json", "{//test\n}\n");
    f.write("deploy.yaml", "host: !Ref Host\n");
    let id = "omnicaliber/name-sets";
    for mode in ["strict", "configured"] {
        let args = ["--selection", mode, "--rule", id];
        for coverage in [&[][..], &["--rule-coverage", "--output-format", "json"]] {
            let out = f.check(&[&args[..], coverage].concat(), &["."]);
            assert!(out.status.success(), "{}", text(&out));
            if !coverage.is_empty() {
                let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
                let row = &report["rule_coverage"][id];
                assert_eq!(row["completed"], 1, "{report}");
                assert_eq!(row["empty"], 3, "{report}");
            }
        }
    }
    for path in ["tsconfig.json", "deploy.yaml"] {
        let out = f.check(
            &["--rule", id, "--rule", "omnicaliber/json-schema"],
            &[path],
        );
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    }
    f.write(".env.example", "HOST=x\n");
    let out = f.check(&["--rule", id, "--rule-coverage"], &["."]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let log = text(&out);
    assert!(log.contains(r#""PORT" is missing"#), "{log}");
}

#[test]
fn name_sets_fail_on_malformed_selected_records() {
    for (path, source) in [("a.json", "{//test\n}"), ("a.yaml", "names: !Ref Names")] {
        let f = names_fixture(
            "selected-records",
            serde_json::json!({"file":path,"select":{"items_at":"/names"}}),
            names_in("b.md"),
            "equal",
        );
        f.write(path, source);
        f.write("b.md", "alpha");
        let out = f.check(&["--rule", "omnicaliber/name-sets"], &[path]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    }
}

#[test]
fn name_sets_compare_only_the_named_environment_sample() {
    let sample = ".env.example";
    let f = names_fixture(
        "env-sample",
        serde_json::json!({
            "file":sample,"select":{"pattern":"(?m)^([A-Z][A-Z0-9_]*)="}
        }),
        registry(),
        "equal",
    );
    f.git(&["init", "-q"]);
    f.write("rules.ts", "const RULES = {HOST: true, PORT: true};");
    f.write(sample, "HOST=example\nPORT=80\n");
    f.git(&["add", sample, "rules.ts"]);
    fs::write(f.0.join(".env"), [0xff]).unwrap();
    for paths in [&["rules.ts", sample][..], &[sample], &["."]] {
        let out = f.check(&[], paths);
        assert!(out.status.success(), "{}", text(&out));
    }
    let report = f.json(&["."]);
    assert!(
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|artifact| !artifact["path"].as_str().unwrap().contains(".env")),
        "{report}"
    );
    f.write(sample, "HOST=example\nOLD_PORT=80\n");
    for paths in [&["rules.ts", sample][..], &[sample], &["rules.ts"]] {
        let out = f.check(&[], paths);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        for message in [
            r#""PORT" is missing from .env.example"#,
            r#""OLD_PORT" is missing from rules.ts"#,
        ] {
            assert_eq!(log.matches(message).count(), 1, "{log}");
        }
    }
}

#[test]
fn staged_exact_text_inputs_trigger_name_sets() {
    for sample in [".env.example", ".slugignore", "names.txt"] {
        let f = names_fixture("staged-text", names_in(sample), registry(), "equal");
        f.git(&["init", "-q"]);
        f.write("rules.ts", "const RULES = {alpha: true};");
        f.write("other.md", "unrelated");
        fs::write(f.0.join("other.unknown"), [0xff]).unwrap();
        for flags in [&["--pre-commit"][..], &["--pre-commit", "--force-exclude"]] {
            f.write(sample, "alpha");
            let clean = f.check(flags, &[sample]);
            assert!(clean.status.success(), "{}", text(&clean));
            f.write(sample, "beta");
            for paths in [&[sample][..], &[sample, "other.md", "other.unknown"]] {
                let out = f.check(flags, paths);
                let log = text(&out);
                assert_eq!(out.status.code(), Some(1), "{paths:?}: {log}");
                for message in [
                    format!(r#""alpha" is missing from {sample}"#),
                    r#""beta" is missing from rules.ts"#.to_owned(),
                ] {
                    assert_eq!(log.matches(&message).count(), 1, "{log}");
                }
            }
            fs::write(f.0.join(sample), [0xff]).unwrap();
            let failed = f.check(flags, &[sample]);
            assert_eq!(failed.status.code(), Some(2), "{}", text(&failed));
        }

        f.write(sample, "beta");
        let config = f.0.join("omnicaliber.json");
        let mut policy: serde_json::Value =
            serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        policy["exclude"] = serde_json::json!([sample]);
        f.write("omnicaliber.json", &policy.to_string());
        let excluded = f.check(&["--pre-commit", "--force-exclude"], &[sample]);
        assert!(excluded.status.success(), "{}", text(&excluded));
        let explicit = f.check(&["--pre-commit"], &[sample]);
        assert_eq!(explicit.status.code(), Some(1), "{}", text(&explicit));

        policy["overrides"] = serde_json::json!([{
            "files": [sample], "rules": {"omnicaliber/name-sets": {"enabled": false}}
        }]);
        f.write("omnicaliber.json", &policy.to_string());
        let disabled = f.check(&["--pre-commit"], &[sample]);
        assert!(disabled.status.success(), "{}", text(&disabled));
    }
}

#[test]
fn only_the_declaring_rule_gets_the_text_fallback() {
    let f = Fixture::new(
        "exact-input-scope",
        r#"
        "omnicaliber/no-em-dash": {},
        "omnicaliber/name-sets": {"options":{"comparisons":[{
            "left":{"file":"INVENTORY","select":{"pattern":"(alpha)"}},
            "right":{"file":"list.md","select":{"pattern":"(alpha)"}},
            "relation":"equal"
        }]}}"#,
    );
    f.write("INVENTORY", "alpha \u{2014} first");
    f.write("list.md", "alpha");
    let implicit = f.json(&["INVENTORY"]);
    assert_eq!(
        implicit["artifacts"][0]["findings"],
        serde_json::json!([]),
        "{implicit}"
    );
    let explicit = f.json_with(&["--format", "text"], &["INVENTORY"]);
    assert_eq!(
        explicit["artifacts"][0]["findings"][0]["rule_id"], "omnicaliber/no-em-dash",
        "{explicit}"
    );
}

#[test]
fn exact_inventory_requires_readable_text() {
    let f = names_fixture(
        "inventory",
        names_in("INVENTORY"),
        names_in("r.md"),
        "equal",
    );
    f.write("r.md", "alpha beta");
    for bytes in [None, Some(vec![0xff])] {
        if let Some(bytes) = bytes {
            fs::write(f.0.join("INVENTORY"), bytes).unwrap();
        }
        let out = f.check(&[], &["r.md"]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(text(&out).contains("INVENTORY"));
        assert!(!text(&out).contains("is missing from"));
    }
    f.write("INVENTORY", "alpha beta");
    assert!(f.check(&[], &["INVENTORY"]).status.success());
    f.write("INVENTORY", "alpha");
    for args in [&[][..], &["--format", "text"]] {
        let out = f.check(args, &["INVENTORY"]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out));
        assert!(text(&out).contains(r#""beta" is missing from INVENTORY"#));
    }
    f.write("OTHER", "alpha");
    assert_eq!(f.check(&[], &["OTHER"]).status.code(), Some(2));
}

#[test]
fn name_sets_reject_unsupported_source_formats() {
    for path in [
        "r.csv",
        "*.example",
        "../inventory",
        "/inventory",
        "a//file",
        "a/./file",
        "C:/inventory",
        r"a\inventory",
    ] {
        let f = names_fixture(
            "unsupported-names",
            names_in(path),
            names_in("r.md"),
            "equal",
        );
        f.write("r.md", "alpha");
        let out = f.check(&[], &["r.md"]);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(2), "{log}");
        assert!(
            log.contains("supported checkout-relative file") && log.contains(&format!("{path:?}")),
            "{log}"
        );
    }
}

#[test]
fn preview_reports_possible_collection_writes() {
    let f = Fixture::new("preview-writes", "");
    for path in ["menu.js", "menu.ts", "menu.tsx"] {
        f.write(
            path,
            r#"const MENU = ["home"]; MENU.push("extra"); if (flag) MENU[0] = "new";"#,
        );
        let out = f.invoke(&["plugin", "preview-declarations", path]);
        assert!(out.status.success(), "{}", text(&out));
        let view: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let declarations = view["facts"]["declarations"].as_array().unwrap();
        assert_eq!(declarations.len(), 3, "{view}");
        for (write, reason) in declarations[1..]
            .iter()
            .zip(["possible mutating call", "property update"])
        {
            assert_eq!(write["name"], "MENU");
            assert_eq!(write["value"]["reason"], reason, "{view}");
        }
    }
}

#[test]
fn name_sets_keep_independent_findings_when_a_registry_changes() {
    for path in ["registry.py", "registry.ts", "registry.tsx"] {
        let python = path == "registry.py";
        let source = if python {
            "RULES = {'home': True}\nalias = RULES\nalias['extra'] = True\nOTHER = {'home': True, 'lost': True}"
        } else {
            "const RULES = {home:true}; const alias = RULES; alias.extra = true; const OTHER = {home:true, lost:true};"
        };
        let pair = |name: &str| {
            serde_json::json!({
                "left":{"file":path,"select":{"keys":name}},
                "relation":"equal",
                "right":{"file":"names.md","select":{"pattern":"(home|extra)"}}
            })
        };
        let comparisons = serde_json::json!([pair("RULES"), pair("OTHER")]);
        let f = Fixture::new(
            "updated-registry",
            &format!(r#""omnicaliber/name-sets": {{"options":{{"comparisons":{comparisons}}}}}"#),
        );
        f.write("names.md", "home");
        let files = [path, "names.md"];
        f.write(path, source);
        let out = f.check(&[], &files);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(2), "{log}");
        assert!(
            log.contains("ambiguous declaration") && log.contains("lost"),
            "{log}"
        );
        if python {
            continue;
        }
        f.write(
            path,
            "const RULES = {home:true}; RULES.extra = true; const OTHER = {home:true};",
        );
        let out = f.check(&[], &files);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(text(&out).contains("ambiguous declaration"));
        f.write(path, "const RULES = {home:true}; if (flag) RULES[key] = true; const OTHER = {home:true, lost:true};");
        let out = f.check(&[], &files);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(2), "{log}");
        assert!(
            log.contains("ambiguous declaration") && log.contains("lost"),
            "{log}"
        );
        f.write(path, "const RULES = {home:true}; RULES.home; { const RULES = {}; RULES.extra = true; } const OTHER = {home:true};");
        let out = f.check(&[], &files);
        assert!(out.status.success(), "{}", text(&out));
    }
}

#[test]
fn name_sets_locate_each_difference_and_ignore_other_scopes() {
    let f = names_fixture("registry", registry(), docs("README.md"), "equal");
    let files = ["rules.ts", "README.md"];
    f.write(files[0], "const OTHER = {ignore:1};\nconst RULES = {'ads-hide':{nested:true}, 'cookie-banner':1,\n 'tracking-pixel': true};");
    f.write(files[1], "# `elsewhere`\n## Supported rules\n- `cookie-banner`\n- `ads-hide`\n- `popup-block`\n## More\n`tracking-pixel`");
    let out = f.check(&[], &files);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(
        log.contains("rules.ts:3:2:")
            && log.contains("README.md section")
            && log.contains("tracking-pixel"),
        "{log}"
    );
    assert!(
        log.contains("README.md:5:4:")
            && log.contains("rules.ts declaration")
            && log.contains("popup-block"),
        "{log}"
    );
    f.write(files[1], "## Supported rules\n`cookie-banner` `tracking-pixel` `ads-hide` `ads-hide`\n## More\n`ignore-me`");
    let out = f.check(&[], &files);
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn name_sets_explanations_do_not_remove_members_or_exempt_the_other_side() {
    let mut left = docs("left.md");
    left["allow_extra"] = serde_json::json!([
        {"name":"shared","reason":"Optional on the right"},
        {"name":"demo","reason":"Example only"}, "left"
    ]);
    let f = names_fixture("explained", left.clone(), docs("right.md"), "equal");
    let files = ["left.md", "right.md"];
    f.write(files[0], "## Supported rules\n`shared` `demo` `left`");
    f.write(files[1], "## Supported rules\n`shared`");
    let out = f.check(&[], &files);
    assert!(out.status.success(), "{}", text(&out));
    f.write(files[0], "## Supported rules\n`demo`");
    let out = f.check(&[], &files);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("right.md:2:2:"));
    left["allow_extra"][0]["reason"] = serde_json::json!(" ");
    let invalid = names_fixture("blank", left, docs("right.md"), "equal");
    invalid.write(files[0], "## Supported rules");
    assert!(text(&invalid.check(&[], &files[..1])).contains("nonblank reason"));
}

#[test]
fn name_sets_direction_and_exceptions() {
    for relation in ["subset", "superset"] {
        let mut quick = docs("quick.md");
        quick["allow_extra"] = serde_json::json!(["demo"]);
        let reference = docs("reference.md");
        let (left, right) = if relation == "subset" {
            (quick, reference)
        } else {
            (reference, quick)
        };
        let f = names_fixture(relation, left, right, relation);
        let files = ["quick.md", "reference.md"];
        f.write(files[0], "## Supported rules\n`demo` `foo`");
        f.write(files[1], "## Supported rules\n`bar` `foo`");
        let out = f.check(&[], &files);
        assert!(out.status.success(), "{}", text(&out));
        f.write(files[1], "## Supported rules\n`Foo`");
        let reference_only = f.check(&[], &["reference.md"]);
        assert_eq!(
            reference_only.status.code(),
            Some(1),
            "{}",
            text(&reference_only)
        );
        assert!(text(&reference_only).contains(r#""foo" is missing from reference.md"#));
        assert!(!text(&reference_only).contains("demo"));
        let quick_only = f.check(&[], &["quick.md"]);
        assert_eq!(quick_only.status.code(), Some(1), "{}", text(&quick_only));
        assert!(text(&quick_only).contains("quick.md:2:9:"));
        let out = f.check(&[], &files);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out));
        assert!(text(&out).contains("quick.md:2:9:"), "{}", text(&out));
    }
}

#[test]
fn name_sets_distinguish_partial_and_empty_objects() {
    let f = names_fixture(
        "objects",
        registry(),
        serde_json::json!({"file":"rules.py","select":{"keys":"INDEX"}}),
        "equal",
    );
    let files = ["rules.ts", "rules.py"];
    f.write(files[1], "INDEX = {'b':1, 'a':2}");
    f.write(files[0], "const RULES = {a: true, b: false};");
    let out = f.check(&[], &files);
    assert!(out.status.success(), "{}", text(&out));
    f.write(files[0], "const RULES = {};");
    let out = f.check(&[], &files);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("rules.py:1:10:"), "{}", text(&out));
    f.write(files[0], "const RULES = {c:1, ...more};");
    let out = f.check(&[], &files);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(
        log.contains("unresolved object keys") && log.contains("rules.ts:1:16:"),
        "{log}"
    );
    assert!(!log.contains("missing from rules.ts"), "{log}");
}

#[test]
fn name_sets_require_both_scopes() {
    let f = names_fixture("scopes", registry(), docs("README.md"), "equal");
    f.write("rules.ts", "const RULES = {a:true};");
    for source in [
        None,
        Some("# Wrong"),
        Some("## Supported rules\n## Supported rules"),
    ] {
        if let Some(source) = source {
            f.write("README.md", source);
        }
        let out = f.check(&[], &["rules.ts"]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(!text(&out).contains("is missing from"), "{}", text(&out));
    }
    f.write("README.md", "## Supported rules\n");
    assert_eq!(f.check(&[], &["rules.ts"]).status.code(), Some(1));
    f.write("rules.ts", "const RULES = build();");
    assert_eq!(f.check(&[], &["README.md"]).status.code(), Some(2));
}

#[test]
fn name_sets_keep_occurrences_when_one_capture_fails() {
    let f = names_fixture(
        "partial",
        serde_json::json!({"file":"list.md","select":{"section":"One","pattern":"item:([a-z]*)"}}),
        serde_json::json!({"file":"list.md","select":{"section":"Two","pattern":"item:([a-z]*)"}}),
        "equal",
    );
    f.write(
        "list.md",
        "# One\nitem:a item:\n## Nested\nitem:a\n# Two\nitem:b\n",
    );
    let out = f.check(&[], &["list.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert_eq!(log.matches("missing or empty capture").count(), 1, "{log}");
    assert!(
        log.contains("list.md:2:6:") && log.contains("list.md:4:6:"),
        "{log}"
    );
    assert!(!log.contains("list.md:6:6:"), "{log}");
}

#[test]
fn name_sets_reject_ambiguous_extractors_and_unsafe_paths() {
    for select in [
        serde_json::json!({"pattern":"no group"}),
        serde_json::json!({"pattern":"(a)(b)"}),
        serde_json::json!({"pattern":"(a)","keys":"INDEX"}),
        serde_json::json!({"pattern":"("}),
    ] {
        let side = serde_json::json!({"file":"list.md","select":select});
        let f = names_fixture("invalid", side, registry(), "equal");
        f.write("list.md", "hello");
        f.write("rules.ts", "const RULES = {};");
        assert_eq!(f.check(&[], &["list.md"]).status.code(), Some(2));
    }
    let f = names_fixture("path", docs("../outside.md"), registry(), "equal");
    f.write("rules.ts", "const RULES = {};");
    let out = f.check(&[], &["rules.ts"]);
    assert!(text(&out).contains("checkout-relative"), "{}", text(&out));
}

#[test]
fn project_policy_counts_uncertain_sync_as_abstention() {
    let decisions = Decisions::start();
    let fixture = consistency("trial-abstention", &decisions);
    decisions.answer(0.95, 0.3);
    fixture.write(
        "suite.json",
        &serde_json::json!({"config":"omnicaliber.json","cases":[{
            "name":"inconclusive","path":"server/events.py","text":EVENTS_ARCHIVED,
            "expect":[{"rule":"omnicaliber/sync-consistency","lines":[1]},
                      {"rule":"omnicaliber/no-em-dash","lines":[]}]
        }]})
        .to_string(),
    );
    fixture.write("prices.json",r#"{"source":"mock","budget_usd":1,"models":{"tev1:4b":{"per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}"#);
    let output = fixture.invoke(&[
        "test",
        "suite.json",
        "--budget",
        "prices.json",
        "--fresh-trials",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    let log = text(&output);
    assert!(
        log.contains("fresh_decisions=1 failures=0 abstentions=1"),
        "{log}"
    );
    assert!(
        log.contains("fresh_decisions=0 failures=0 abstentions=1"),
        "{log}"
    );
}

#[test]
fn name_sets_case_is_local_to_each_comparison() {
    use serde_json::json;
    let side = |file| json!({"file":file,"select":{"pattern":"method (\\w+)" }});
    let exact = json!({"left":side("a.md"),"right":side("b.md"),"relation":"equal"});
    let mut folded = exact.clone();
    folded["case_sensitive"] = json!(false);
    let f = Fixture::new(
        "case",
        &format!(r#""omnicaliber/name-sets": {{"options":{{"comparisons":[{exact},{folded}]}}}}"#),
    );
    f.write("a.md", "method GET\nmethod get\nMETHOD ignored");
    f.write("b.md", "method get");
    let files = ["a.md", "b.md"];
    let log = text(&f.check(&[], &files));
    assert_eq!(log.matches("is missing from").count(), 1, "{log}");
    assert!(
        log.contains("a.md:1:8:") && log.contains(r#""GET" is missing"#),
        "{log}"
    );
    let report = f.json_with(&["--rule-coverage"], &files);
    let counts = &report["rule_coverage"]["omnicaliber/name-sets"]["target_selections"];
    assert_eq!(counts[0]["selected"], 2);
    assert_eq!(counts[2]["selected"], 1);
}

#[test]
fn name_sets_fold_ascii_in_every_component_and_side_exception() {
    use serde_json::json;
    let side = |file, extra| json!({"file":file,"select":{"pattern":"(\\w+) (/\\w+)"},"allow_extra":[extra]});
    for (relation, expected) in [("equal", 4), ("subset", 2), ("superset", 2)] {
        let pair = json!({"case_sensitive":false,"relation":relation,
            "left":side("a.md", ["post","/LOCAL"]), "right":side("b.md", ["delete","/extra"])});
        let f = Fixture::new(
            "case-tuples",
            &format!(r#""omnicaliber/name-sets": {{"options":{{"comparisons":[{pair}]}}}}"#),
        );
        f.write("a.md", "GET /Projects\nPOST /local\nGeT /Ä\nGET /Ä");
        f.write("b.md", "get /projects\nDELETE /Extra\nPUT /Ä\nget /ä");
        let log = text(&f.check(&[], &["a.md", "b.md"]));
        assert_eq!(log.matches("is missing from").count(), expected, "{log}");
        if relation != "superset" {
            assert!(
                log.contains("a.md:3:1:")
                    && log.contains(r#"["GeT", "/Ä"]"#)
                    && log.contains("a.md:4:1:"),
                "{log}"
            );
        }
        if relation != "subset" {
            assert!(log.contains(r#"["PUT", "/Ä"]"#), "{log}");
        }
    }
}

#[test]
fn name_sets_identify_failed_sides_without_claiming_zero_names() {
    use serde_json::json;
    let f = Fixture::new("coverage-unavailable", "");
    f.git(&["init", "-q"]);
    let id = "omnicaliber/name-sets";
    let config = json!({"rules":{(id):{"options":{"comparisons":[
        {"left":docs("a.md"),"right":docs("b.md"),"relation":"equal"},
        {"left":names_in("a.md"),"right":names_in("b.md"),"relation":"equal"}
    ]}}}});
    f.write("omnicaliber.json", &config.to_string());
    for path in ["a.md", "b.md"] {
        f.write(path, "alpha");
    }
    let out = f.check(&["--rule-coverage"], &["a.md", "b.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(log.contains("Comparison 0 (incomplete,"), "{log}");
    assert!(
        log.contains("comparisons[0].left (a.md): count unavailable"),
        "{log}"
    );
    assert!(
        log.contains("comparisons[0].right (b.md): count unavailable"),
        "{log}"
    );
    assert!(log.contains("Comparison 1 (completed,"), "{log}");
    assert!(
        !log.contains("0 names selected") && !log.contains("stop.status"),
        "{log}"
    );
    let report = f.json_with(&["--rule-coverage"], &["a.md"]);
    assert_eq!(
        report["rule_coverage"][id]["target_selections"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn name_sets_group_pairs_and_report_each_required_side_once() {
    use serde_json::json;
    let id = "omnicaliber/name-sets";
    let f = names_fixture(
        "coverage-pairs",
        names_in("a.md"),
        names_in("b.md"),
        "equal",
    );
    f.git(&["init", "-q"]);
    for file in ["a.md", "b.md", "other.md"] {
        f.write(file, "nothing");
    }
    let mut pairs =
        vec![json!({"left":names_in("a.md"),"right":names_in("b.md"),"relation":"equal"}); 7];
    let configure = |pairs: &[serde_json::Value]| {
        f.write(
            "omnicaliber.json",
            &json!({"rules":{(id):{"options":{"comparisons":pairs}}}}).to_string(),
        );
    };
    configure(&pairs);
    let args = ["--rule-coverage", "--rule", id];
    let files = ["a.md", "b.md", "other.md"];
    let out = f.check(&args, &files);
    let log = text(&out);
    assert!(out.status.success(), "{log}");
    assert!(log.contains("paths: 2 completed"), "{log}");
    assert!(
        log.contains("Paths outside all comparison patterns: 1"),
        "{log}"
    );
    assert!(!log.contains("no comparisons for this path"), "{log}");
    let lines: Vec<_> = log.lines().collect();
    assert_eq!(log.matches("names selected").count(), 14, "{log}");
    for i in 0..7 {
        let start = lines
            .iter()
            .position(|line| line.contains(&format!("Comparison {i} (completed,")))
            .unwrap();
        assert!(
            lines[start + 1].contains(&format!("comparisons[{i}].left (a.md): 0 names selected")),
            "{log}"
        );
        assert!(
            lines[start + 2].contains(&format!("comparisons[{i}].right (b.md): 0 names selected")),
            "{log}"
        );
    }

    for side in ["left", "right"] {
        pairs[0][side]["require_match"] = json!(true);
    }
    configure(&pairs);
    let out = f.check(&args, &files);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(log.contains("Comparison 0 (incomplete,"), "{log}");
    assert!(log.contains("Comparison 1 (completed,"), "{log}");
    assert_eq!(
        log.matches("require_match selected 0 names").count(),
        2,
        "{log}"
    );
    for (path, side) in [("a.md", "left"), ("b.md", "right")] {
        assert!(
            log.lines().any(|line| line.starts_with(path)
                && line.contains(&format!("comparisons[0].{side}"))
                && line.contains(r#"stop.status = "failed""#)),
            "{log}"
        );
    }
    let report = f.json_with(&args, &files[..2]);
    for artifact in report["artifacts"].as_array().unwrap() {
        assert_eq!(
            artifact["failures"].as_array().unwrap().len(),
            2,
            "{report}"
        );
    }
    pairs[1]["left"]["require_match"] = json!(true);
    configure(&pairs);
    let log = text(&f.check(&[], &files));
    assert_eq!(
        log.matches("require_match selected 0 names").count(),
        3,
        "{log}"
    );
}

#[test]
fn name_sets_count_distinct_names_and_require_each_side_independently() {
    use serde_json::json;
    let id = "omnicaliber/name-sets";
    let empty = |file| json!({"file":file,"select":{"pattern":"FETCH ([a-z]+)"}});
    let mut pair = json!({"left":empty("a.md"),"right":names_in("b.md"),"relation":"subset"});
    let f = names_fixture(
        "side-counts",
        pair["left"].clone(),
        pair["right"].clone(),
        "subset",
    );
    f.git(&["init", "-q"]);
    f.write("a.md", "alpha");
    f.write("b.md", "beta beta");
    let args = ["--rule-coverage", "--error-on", "missing-comparison-file"];
    let out = f.check(&args, &["a.md"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("comparisons[0].left (a.md): 0 names selected"),
        "{}",
        text(&out)
    );
    let row = &f.json_with(&args, &["a.md", "b.md"])["rule_coverage"][id];
    let counts = &row["target_selections"];
    assert_eq!(counts.as_array().unwrap().len(), 2);
    assert_eq!(counts[0]["selected"], 0);
    assert_eq!(counts[1]["selected"], 1);
    let configure = |pairs| {
        f.write(
            "omnicaliber.json",
            &json!({"rules":{(id):{"options":{"comparisons":pairs}}}}).to_string(),
        );
    };
    pair["right"] = empty("b.md");
    pair["relation"] = json!("equal");
    configure(json!([pair]));
    assert!(f.check(&args, &["b.md"]).status.success());
    pair["right"]["require_match"] = json!(true);
    configure(json!([pair,{"left":names_in("a.md"),"right":names_in("b.md"),"relation":"equal"}]));
    let out = f.check(&args, &["a.md"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(
        text(&out).contains("comparisons[0].right"),
        "{}",
        text(&out)
    );
    let report = f.json_with(&args, &["a.md"]);
    assert_eq!(report["rule_coverage"][id]["status"], "incomplete");
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 3, "{report}");
    assert_eq!(
        findings
            .iter()
            .filter(|f| f["message"]
                .as_str()
                .unwrap()
                .starts_with("\"beta\" is missing"))
            .count(),
        2
    );
    fs::remove_file(f.0.join("b.md")).unwrap();
    let report = f.json_with(&["--rule-coverage"], &["a.md"]);
    let row = &report["rule_coverage"][id];
    assert_eq!(row["status"], "incomplete");
    assert!(
        row["target_selections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["file"] == "a.md")
    );
}

#[test]
fn name_sets_scope_decoded_items_and_keys() {
    let f = names_fixture(
        "scoped",
        serde_json::json!({"file":"ci.yaml","select":{"items_at":"/jobs/docs/hooks"}}),
        serde_json::json!({"file":"package.json","select":{"keys_at":"/scripts"}}),
        "equal",
    );
    f.git(&["init", "-q"]);
    f.write(
        "package.json",
        r#"{"scripts":{"alpha":"other", "b\u0065ta":"command"},"other":1}"#,
    );
    f.write(
        "ci.yaml",
        "title: beta\njobs:\n  docs:\n    hooks: [alpha, alpha]\n",
    );
    for path in ["ci.yaml", "package.json"] {
        let out = f.check(&[], &[path]);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        assert!(
            log.contains(r#""beta" is missing"#) && log.contains("package.json:1:30"),
            "{log}"
        );
    }
    f.write(
        "ci.yaml",
        "jobs:\n    docs:\n        hooks:\n          - beta\n          - alpha\n",
    );
    assert!(f.check(&[], &["ci.yaml"]).status.success());
    for yaml in [
        "jobs: {}",
        "jobs: {docs: {hooks: alpha}}",
        "jobs: {docs: {hooks: [], hooks: [beta]}}",
    ] {
        f.write("ci.yaml", yaml);
        let out = f.check(&[], &["package.json"]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(!text(&out).contains("is missing from"));
    }
    f.write("ci.yaml", "jobs: {docs: {hooks: [alpha]}}");
    f.write("package.json", r#"{"scripts":{},"scripts":{}}"#);
    let out = f.check(&[], &["ci.yaml"]);
    assert!(text(&out).contains("duplicate JSON key"), "{}", text(&out));
}

#[test]
fn name_sets_keep_peer_locations_separate_from_check_coverage() {
    let side = |file: &str| serde_json::json!({"file":file,"select":{"pattern":"GET (/[ab])"}});
    let f = names_fixture(
        "focused-routes",
        side("specs/*.md"),
        side("app.ts"),
        "equal",
    );
    f.git(&["init", "-q"]);
    f.write("specs/a.md", "GET /a");
    f.write("specs/b.md", "GET /a");
    f.write("app.ts", "const routes = [\"GET /a\", \"GET /b\"];\n// GET /b\n// omnicaliber-disable-next-line omnicaliber/name-sets: example\n// GET /b\n");
    for paths in [&["specs"][..], &["specs", "app.ts"]] {
        let log = text(&f.check(&[], paths));
        assert_eq!(log.matches("is missing from").count(), 2, "{log}");
        for at in ["app.ts:1:32:", "app.ts:2:8:"] {
            assert!(log.lines().any(|line| line.starts_with(at)), "{log}");
        }
        let report = f.json(paths);
        let files = report["artifacts"].as_array().unwrap();
        assert_eq!(files.len(), paths.len() + 1, "{report}");
        let mut rows = Vec::new();
        for file in files {
            for finding in file["findings"].as_array().unwrap() {
                let primary = &finding["fragments"][0];
                assert_eq!(
                    primary["path"].as_str().or_else(|| file["path"].as_str()),
                    Some("app.ts"),
                    "{report}"
                );
                assert_eq!(primary["excerpt"], "/b");
                assert!(
                    finding["related"].to_string().contains("specs/a.md"),
                    "{report}"
                );
                rows.push((
                    primary["line"].as_u64().unwrap(),
                    primary["column"].as_u64().unwrap(),
                ));
            }
        }
        rows.sort_unstable();
        assert_eq!(rows, [(1, 32), (2, 8)]);
    }
    let out = Fixture::invoke_from(
        &f.0.join("specs"),
        &["check", "--config", "../omnicaliber.json", "."],
    );
    let peer = f.0.join("app.ts").canonicalize().unwrap();
    assert!(
        text(&out).contains(&format!("{}:1:32:", peer.display())),
        "{}",
        text(&out)
    );
    let output = f.check(&["--output-format", "sarif"], &["specs"]);
    let sarif: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let location = &sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "app.ts");
    assert_eq!(location["region"]["byteOffset"], 31);
    let written = f.check(&["--write-baseline", "accepted.json"], &["specs"]);
    assert!(written.status.success(), "{}", text(&written));
    let accepted = f.check(&["--baseline", "accepted.json"], &["specs"]);
    assert!(accepted.status.success(), "{}", text(&accepted));
    fs::remove_file(f.0.join("app.ts")).unwrap();
    let missing = f.check(&["--baseline", "accepted.json"], &["specs"]);
    assert_eq!(missing.status.code(), Some(2), "{}", text(&missing));
    let report = f.json_with(&["--baseline", "accepted.json"], &["specs"]);
    for file in report["artifacts"].as_array().unwrap() {
        assert_eq!(file["findings"], serde_json::json!([]), "{report}");
    }
}

#[test]
fn name_sets_compare_operations_across_the_current_union() {
    let side =
        |file: &str| serde_json::json!({"file":file,"select":{"pattern":"(GET|PUT) (/[a-z]+)"}});
    let f = names_fixture("operations", side("server.ts"), side("specs/*.md"), "equal");
    f.git(&["init", "-q"]);
    f.write("server.ts", "// GET /projects\n// PUT /users\n");
    f.write("specs/a.md", "PUT /projects\n");
    f.write("specs/b.md", "GET /users\n");
    for paths in [
        &["server.ts"][..],
        &["specs/a.md"],
        &["specs/b.md", "specs/a.md"],
        &["server.ts", "specs/a.md", "specs/b.md"],
    ] {
        let out = f.check(&["--pre-commit", "--force-exclude"], paths);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        assert_eq!(log.matches("is missing from").count(), 4, "{log}");
        assert!(
            log.contains("specs/b.md:1:1") && log.contains("server.ts:2:4"),
            "{log}"
        );
    }
    f.write("specs/a.md", "GET /projects\n");
    f.write("specs/b.md", "");
    assert_eq!(f.check(&[], &["specs/b.md"]).status.code(), Some(1));
    f.write("specs/c.md", "PUT /users\nGET /projects");
    let audit = ["--error-on", "missing-comparison-file"];
    let out = f.check(&audit, &["server.ts"]);
    assert!(out.status.success(), "{}", text(&out));
    fs::remove_file(f.0.join("specs/c.md")).unwrap();
    assert_eq!(f.check(&[], &["server.ts"]).status.code(), Some(1));
    fs::remove_dir_all(f.0.join("specs")).unwrap();
    f.write("specs/other.rs", "");
    let out = f.check(&[], &["server.ts"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!text(&out).contains("is missing from"));
    assert_eq!(f.check(&audit, &["specs/other.rs"]).status.code(), Some(2));
    f.write("specs/checkout.md", "GET /projects\nPUT /users");
    let suite = serde_json::json!({"config":"omnicaliber.json","cases":[{
        "name":"isolated","check":["server.ts"],"files":[
            {"path":"server.ts","text":"// GET /projects"},
            {"path":"specs/fixture.md","text":""}
        ],"expect":[{"rule":"omnicaliber/name-sets","lines":[1]}]
    }]});
    f.write("suite.json", &suite.to_string());
    let out = f.invoke(&["test", "suite.json"]);
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn name_sets_partial_group_keeps_only_proven_differences() {
    let f = names_fixture(
        "partial-group",
        names_in("server.md"),
        serde_json::json!({"file":"specs/*.json","select":{"items_at":"/names"},"require_match":true}),
        "equal",
    );
    f.git(&["init", "-q"]);
    f.write("server.md", "alpha");
    f.write("specs/a.json", r#"{"names":["beta"]}"#);
    f.write("specs/b.json", "{");
    let out = f.check(&[], &["server.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(
        log.contains("specs/b.json")
            && log.contains(r#""beta" is missing"#)
            && !log.contains(r#""alpha" is missing"#),
        "{log}"
    );
    f.write("specs/b.json", r#"{"names":[]}"#);
    assert_eq!(f.check(&[], &["server.md"]).status.code(), Some(1));
    f.write("specs/a.json", r#"{"names":[]}"#);
    assert!(text(&f.check(&[], &["server.md"])).contains("require_match selected 0"));
}

#[test]
fn name_sets_keep_tuple_boundaries_and_exempt_only_exact_pairs() {
    let f = names_fixture(
        "tuple",
        serde_json::json!({"file":"a.md","select":{"pattern":"([a-z]+):([a-z]+)"},
            "allow_extra":[{"name":["a","bc"],"reason":"internal"}]}),
        serde_json::json!({"file":"b.md","select":{"pattern":"([a-z]+):([a-z]+)"}}),
        "equal",
    );
    f.git(&["init", "-q"]);
    f.write("a.md", "a:bc");
    f.write("b.md", "ab:c");
    let out = f.check(&[], &["a.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert_eq!(log.matches("is missing from").count(), 1, "{log}");
    assert!(log.contains(r#"["ab", "c"] is missing"#), "{log}");
}

#[test]
fn name_sets_audit_applies_overrides_before_the_group_limit() {
    let f = Fixture::new("audit-limit", "");
    f.write("other.md", "alpha");
    f.write("server.md", "alpha");
    let config = serde_json::json!({"overrides":[{"files":["specs/0.md"],"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":names_in("server.md"),"right":names_in("specs/*.md"),"relation":"equal"
    }]}}}}]});
    f.write("omnicaliber.json", &config.to_string());
    for i in 0..=omnicaliber_core::execution::linked_source::MAX_LINKED_FILES {
        f.write(&format!("specs/{i}.md"), "alpha");
    }
    let out = f.check(&["--error-on=missing-comparison-file"], &["other.md"]);
    assert!(text(&out).contains("too many files"), "{}", text(&out));
}

#[test]
fn name_sets_locate_yaml_keys_below_escaped_pointers() {
    let f = names_fixture(
        "yaml-keys",
        names_in("list.md"),
        serde_json::json!({"file":"ci.yaml","select":{"keys_at":"/a~1b/~0"}}),
        "equal",
    );
    f.write("list.md", "alpha");
    f.write(
        "ci.yaml",
        "a/b:\n  '~':\n    alpha: beta\n    beta: alpha\n",
    );
    let out = f.check(&[], &["list.md"]);
    assert!(text(&out).contains("ci.yaml:4:5"), "{}", text(&out));
}

#[test]
fn name_sets_bound_workflows_from_either_member_and_in_isolated_cases() {
    let f = Fixture::new("workflow-limit", "");
    let mut config = serde_json::json!({"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":registry(),"right":{"file":"flows/*.yml","select":{"keys_at":"/jobs"}},"relation":"equal"
    }]}}}});
    let audit = ["--error-on=missing-comparison-file"];
    let registry_text = "const RULES = {alpha: true, beta: true};";
    f.write("rules.ts", registry_text);
    f.write("other.md", "");
    f.write("omnicaliber.json", &config.to_string());
    for i in 0..32 {
        f.write(&format!("flows/{i:02}.yml"), "jobs: {alpha: {}}");
    }
    f.write("flows/31.yml", "jobs: {beta: {}}");
    for path in ["rules.ts", "flows/00.yml"] {
        let out = f.check(&audit, &[path]);
        assert!(out.status.success(), "{}", text(&out));
    }
    let overflow = |limit: usize| {
        for (args, path) in [
            (&[][..], "rules.ts"),
            (&[][..], "flows/00.yml"),
            (&audit[..], "other.md"),
        ] {
            let out = f.check(args, &[path]);
            let log = text(&out);
            assert_eq!(out.status.code(), Some(2), "{log}");
            for detail in ["flows/*.yml", "max_files", &format!("limit {limit}")] {
                assert!(log.contains(detail), "{log}");
            }
            assert!(!log.contains("is missing from"), "{log}");
        }
    };
    f.write("flows/32.yml", "jobs: {alpha: {}}");
    overflow(32);
    let setting = "/rules/omnicaliber~1name-sets/options";
    config.pointer_mut(setting).unwrap()["max_files"] = 64.into();
    f.write("omnicaliber.json", &config.to_string());
    let mut files = vec![serde_json::json!({"path":"rules.ts","text":registry_text})];
    for i in 0..48 {
        let path = format!("flows/{i:02}.yml");
        let yaml = if i == 47 {
            "jobs: {beta: {}}"
        } else {
            "jobs: {alpha: {}}"
        };
        f.write(&path, yaml);
        files.push(serde_json::json!({"path":path,"text":yaml}));
    }
    for path in ["rules.ts", "flows/00.yml", "flows/47.yml"] {
        let out = f.check(&audit, &[path]);
        assert!(out.status.success(), "{}", text(&out));
    }
    f.write("flows/47.yml", "jobs: {gamma: {}}");
    for path in ["rules.ts", "flows/00.yml", "flows/47.yml"] {
        let out = f.check(&[], &[path]);
        let log = text(&out);
        assert_eq!(out.status.code(), Some(1), "{log}");
        assert!(
            log.contains("flows/47.yml") && log.contains("gamma") && log.contains("beta"),
            "{log}"
        );
    }
    f.write("flows/47.yml", "jobs: {beta: {}}");
    for i in 48..64 {
        f.write(&format!("flows/{i}.yml"), "jobs: {alpha: {}}");
    }
    assert!(f.check(&audit, &["rules.ts"]).status.success());
    f.write("flows/64.yml", "jobs: {alpha: {}}");
    overflow(64);
    let suite = serde_json::json!({"config":"omnicaliber.json","cases":[{
        "name":"isolated workflows","check":["rules.ts"],"files":files,"expect":[{"rule":"omnicaliber/name-sets","lines":[]}]
    }]});
    f.write("suite.json", &suite.to_string());
    let out = f.invoke(&["test", "suite.json"]);
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn name_sets_charge_overlapping_peers_once_across_comparisons() {
    let f = Fixture::new("shared-peers", "");
    let pair = |path| serde_json::json!({"left":names_in("index.md"),"right":names_in(path),"relation":"equal"});
    let mut config = serde_json::json!({"rules":{"omnicaliber/name-sets":{"options":{
        "max_files":2,"comparisons":[pair("docs/*.md"),pair("docs/a.md")]
    }}}});
    for path in ["index.md", "docs/a.md", "docs/b.md", "extra.md"] {
        f.write(path, "alpha");
    }
    f.write("omnicaliber.json", &config.to_string());
    assert!(f.check(&[], &["index.md"]).status.success());
    config["rules"]["omnicaliber/name-sets"]["options"]["comparisons"][1] = pair("extra.md");
    f.write("omnicaliber.json", &config.to_string());
    let out = f.check(&[], &["index.md"]);
    let log = text(&out);
    assert_eq!(out.status.code(), Some(2), "{log}");
    assert!(
        log.contains("distinct peers") && log.contains("limit 2") && log.contains("max_files"),
        "{log}"
    );
}

#[test]
fn name_sets_do_not_extend_or_consume_directive_reads() {
    use std::fmt::Write as _;
    let f = Fixture::new(
        "mixed-budgets",
        r#""omnicaliber/sync":{},"omnicaliber/name-sets":{"options":{"max_files":64,"comparisons":[{
        "left":{"file":"index.ts","select":{"pattern":"(alpha)"}},
        "right":{"file":"docs/*.md","select":{"pattern":"(alpha)"}},
        "relation":"equal"
    }]}}"#,
    );
    let mut source = String::from("// alpha\n");
    for i in 0..33 {
        f.write(&format!("docs/{i}.md"), "alpha");
        f.write(&format!("peer{i}.ts"), "export const VALUE = 1;");
        writeln!(
            source,
            "// omnicaliber-sync: peer{i}.ts#VALUE\nexport const V{i} = 1;"
        )
        .unwrap();
        if i == 31 {
            f.write("index.ts", &source);
            let out = f.check(&[], &["index.ts"]);
            assert!(out.status.success(), "{}", text(&out));
        }
    }
    f.write("index.ts", &source);
    let out = f.check(&[], &["index.ts"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(
        text(&out).contains("more than 32 other files"),
        "{}",
        text(&out)
    );
}

#[test]
fn name_sets_reject_invalid_limits_for_a_single_peer() {
    let f = Fixture::new("invalid-limit", "");
    let mut config = serde_json::json!({"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":registry(),"right":names_in("docs.md"),"relation":"equal"
    }]}}}});
    f.write("rules.ts", "const RULES = {alpha:true};");
    f.write("docs.md", "alpha");
    let setting = "/rules/omnicaliber~1name-sets/options";
    for invalid in ["0", "65", "-1", "1.5", "null", "\"64\""] {
        config.pointer_mut(setting).unwrap()["max_files"] = serde_json::from_str(invalid).unwrap();
        f.write("omnicaliber.json", &config.to_string());
        assert_eq!(
            f.check(&[], &["rules.ts"]).status.code(),
            Some(2),
            "{invalid}"
        );
    }
}

#[test]
fn name_sets_keep_a_peer_finding_when_an_earlier_member_exceeds_its_limit() {
    let f = Fixture::new("mixed-override", "");
    let rule = |limit| {
        serde_json::json!({"omnicaliber/name-sets":{"options":{
            "max_files":limit,"comparisons":[{"left":names_in("a.md"),"right":names_in("docs/*.md"),"relation":"equal"}]
        }}})
    };
    f.write("a.md", "alpha");
    f.write("docs/a.md", "alpha");
    f.write("docs/b.md", "beta");
    for limit in [1, 2, 3] {
        let config = serde_json::json!({"rules":rule(2),"overrides":[{"files":["a.md"],"rules":rule(limit)}]});
        f.write("omnicaliber.json", &config.to_string());
        let out = f.check(&[], &["a.md", "docs/a.md"]);
        let log = text(&out);
        assert_eq!(
            out.status.code(),
            Some(if limit == 1 { 2 } else { 1 }),
            "{log}"
        );
        assert_eq!(log.contains("limit 1"), limit == 1, "{log}");
        assert_eq!(log.matches("is missing from").count(), 1, "{log}");
        assert!(log.contains("docs/b.md") && log.contains("beta"), "{log}");
    }
}

#[test]
fn name_sets_keep_paths_and_method_associations() {
    use serde_json::json;
    let side = |file| json!({"file":file,"select":{"pattern":"(\\w+) (/\\w+)"}});
    let mut pair = json!({"case_sensitive":[false,true],"relation":"equal",
        "left":side("a.md"),"right":side("b.md")});
    pair["left"]["allow_extra"] = json!([["post", "/Local"]]);
    let f = Fixture::new("capture-case", "");
    let configure = |pair: &serde_json::Value| {
        f.write(
            "omnicaliber.json",
            &json!({"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[pair]}}}})
                .to_string(),
        );
    };
    configure(&pair);
    f.write("a.md", "POST /Local\nGeT /Users\nPUT /users");
    f.write("b.md", "get /Users\nput /users");
    let run = || f.check(&[], &["a.md", "b.md"]);
    let ok = run();
    assert!(ok.status.success(), "{}", text(&ok));
    f.write("b.md", "get /users\nput /users");
    let log = text(&run());
    assert_eq!(log.matches("is missing from").count(), 2, "{log}");
    assert!(
        log.contains("a.md:2:1:") && log.contains(r#"["GeT", "/Users"]"#),
        "{log}"
    );
    f.write("b.md", "get /users\nput /Users");
    let log = text(&run());
    assert_eq!(log.matches("is missing from").count(), 4, "{log}");
    for invalid in [
        json!([]),
        json!([false]),
        json!([true, true, true]),
        json!([1, 2]),
    ] {
        pair["case_sensitive"] = invalid;
        configure(&pair);
        let output = run();
        assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    }
}

#[test]
fn name_sets_numbered_members_exclude_the_index() {
    use serde_json::json;
    let f = Fixture::new("numbered", "");
    let configure = |pattern| {
        let side =
            |file| json!({"file":file,"select":{"pattern":"ADR-(\\d+)"},"require_match":true});
        let pair = json!({"left":side("adr/index.md"),"relation":"equal","right":side(pattern)});
        f.write(
            "omnicaliber.json",
            &json!({"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[pair]}}}})
                .to_string(),
        );
    };
    configure("adr/[0-9][0-9]*.md");
    f.write("adr/index.md", "ADR-01");
    f.write("adr/1.md", "ADR-99");
    let run = || f.check(&[], &["adr/index.md"]);
    let empty = run();
    assert_eq!(empty.status.code(), Some(2), "{}", text(&empty));
    assert!(text(&empty).contains("no files match"));
    f.write("adr/01-first.md", "ADR-01");
    let ok = run();
    assert!(ok.status.success(), "{}", text(&ok));
    f.write("adr/02-next.md", "ADR-02");
    for output in [run(), f.check(&[], &["adr/02-next.md"])] {
        let log = text(&output);
        assert!(
            log.contains("adr/02-next.md:1:5:") && log.contains("is missing from"),
            "{log}"
        );
    }
    for invalid in [
        "../[0-9]*.md",
        "/adr/[0-9]*.md",
        "[0-9]/a.md",
        "adr/[a-z]*.md",
        "adr/[0-9]**.md",
    ] {
        configure(invalid);
        let log = text(&run());
        assert!(log.contains("checkout-relative"), "{log}");
    }
}

#[test]
fn name_sets_policy_case_selects_one_stable_comparison() {
    use serde_json::json;
    let f = Fixture::new("focus-pair", "");
    let rule = "omnicaliber/name-sets";
    let pair = |id, file| {
        json!({"id":id,"left":{"file":"hooks.md","select":{"pattern":"(alpha)"}},"relation":"equal",
        "right":{"file":file,"select":{"pattern":"(alpha)"}}})
    };
    let hooks = pair("hooks", "a.md");
    let other = pair("other", "missing.md");
    let configure = |pairs| {
        f.write(
            "omnicaliber.json",
            &json!({"rules":{(rule):{"options":{"comparisons":pairs}}}}).to_string(),
        );
    };
    let mut case = json!({"name":"hooks","comparison":"hooks","rules":[rule],"check":["hooks.md"],
        "files":[{"path":"hooks.md","text":"alpha"},{"path":"a.md","text":"alpha"}],
        "expect":[{"rule":rule,"lines":[]}]});
    let run = |case: &serde_json::Value, status| {
        f.write(
            "suite.json",
            &json!({"config":"omnicaliber.json","cases":[case]}).to_string(),
        );
        let output = f.invoke(&["test", "suite.json"]);
        assert_eq!(output.status.code(), Some(status), "{}", text(&output));
        text(&output)
    };
    for pairs in [json!([hooks, other]), json!([other, hooks])] {
        configure(pairs);
        run(&case, 0);
    }
    let mut required = hooks.clone();
    required["left"]["require_match"] = json!(true);
    configure(json!([other, required]));
    case["files"][0]["text"] = json!("");
    let failure = run(&case, 2);
    assert!(
        failure.contains(r#"comparisons["hooks"].left"#),
        "{failure}"
    );
    case["files"][0]["text"] = json!("alpha");
    let mut full = case.clone();
    full.as_object_mut().unwrap().remove("comparison");
    assert!(run(&full, 2).contains("missing.md"));
    case["comparison"] = json!("unknown");
    assert!(run(&case, 2).contains("unknown comparison"));
    for invalid in [json!(0), json!(" "), json!(null)] {
        case["comparison"] = invalid;
        run(&case, 2);
    }
    case["comparison"] = json!("hooks");
    let override_pair = |base| {
        f.write("omnicaliber.json", &json!({
            "rules":{(rule):{"options":{"comparisons":[base]}}},
            "overrides":[{"files":["hooks.md"],"rules":{(rule):{"options":{"comparisons":[hooks]}}}}]
        }).to_string());
    };
    override_pair(&hooks);
    assert!(run(&case, 2).contains("ambiguous comparison"));
    override_pair(&other);
    run(&case, 0);
    case["comparison"] = json!("other");
    assert!(run(&case, 2).contains("does not apply"));
    case["comparison"] = json!("hooks");
    case["files"].as_array_mut().unwrap().pop();
    assert!(run(&case, 2).contains("missing fixture for a.md"));
    configure(json!([hooks, hooks]));
    assert!(run(&case, 2).contains("distinct nonblank"));
}

#[test]
fn name_sets_ids_do_not_duplicate_findings_across_overrides() {
    use serde_json::json;
    let f = Fixture::new("comparison-ownership", "");
    let rule = "omnicaliber/name-sets";
    let settings = |id| {
        json!({"options":{"comparisons":[{
            "id":id, "relation":"equal",
            "left":{"file":"a.md","select":{"pattern":"(alpha)"}},
            "right":{"file":"b.md","select":{"pattern":"(alpha)"}}
        }]}})
    };
    f.write(
        "omnicaliber.json",
        &json!({
            "rules":{(rule):settings("base")},
            "overrides":[{"files":["a.md"],"rules":{(rule):settings("override")}}]
        })
        .to_string(),
    );
    f.write("a.md", "alpha");
    f.write("b.md", "");
    let log = text(&f.check(&[], &["a.md", "b.md"]));
    assert_eq!(log.matches("is missing from").count(), 1, "{log}");
    assert!(log.contains("a.md:1:1:"), "{log}");
}
