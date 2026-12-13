//! `omnicaliber/sync` through `omnicaliber check`: values linked across
//! languages, broken links, suppressions, report evidence, and co-change
//! against a Git base (ADR 0052).
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{fs, path::PathBuf, process::Output};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str, rules: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("omnicaliber-sync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let fixture = Self(root);
        fixture.write("omnicaliber.json", &format!(r#"{{"rules": {{{rules}}}}}"#));
        fixture
    }

    fn write(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn check(&self, args: &[&str], files: &[&str]) -> Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&self.0)
            .args(["--no-env-file", "--config", "omnicaliber.json"])
            .args(args)
            .arg("--")
            .args(files)
            .output()
            .unwrap()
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
    assert!(checks(&fixture.json_with(&["--base", "HEAD"], &["server/events.py"])).is_empty());
    fixture.commit("Archive events");
    assert!(checks(&fixture.json_with(&["--base", "HEAD~1"], &["server/events.py"])).is_empty());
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
                let (status, body) = answered.lock().unwrap().clone();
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
    judged(&fixture, &[]);
    assert_eq!(decisions.requests(), 1);
    let (_, report) = judged(&fixture, &[]);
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
