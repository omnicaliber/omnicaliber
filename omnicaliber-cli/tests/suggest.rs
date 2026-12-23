//! Suggestion CLI contracts: budget admission, review output, and immutable inputs.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(endpoint: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "oc-suggest-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let fixture = Self(root);
        fixture.write("input.md", "Café opens at eight—not nine.\n");
        fixture.json(
            "rules.json",
            &json!({"rules": {"omnicaliber/no-em-dash": {}}}),
        );
        fixture.json("generation.json", &json!({"generation": {"model": "test-model", "endpoint": endpoint, "max_tokens": 1024, "timeout_seconds": 5}, "style": "Preserve meaning and facts."}));
        fixture.budget(0.1);
        fixture
    }
    fn write(&self, name: &str, value: &str) {
        fs::write(self.0.join(name), value).unwrap();
    }
    fn json(&self, name: &str, value: &Value) {
        self.write(name, &value.to_string());
    }
    fn budget(&self, budget: f64) {
        self.json("budget.json", &json!({"source": "test", "budget_usd": budget, "models": {"test-model": {"per_request": 0.01, "input_per_million": 0, "output_per_million": 0, "bytes_per_token": 1, "output_tokens": 1024}}}));
    }
    fn run(&self, extra: &[&str]) -> Output {
        self.run_format(extra, "json")
    }
    fn run_format(&self, extra: &[&str], format: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&self.0)
            .env("OPENROUTER_API_KEY", "test-key")
            .args([
                "suggest",
                "input.md",
                "--config",
                "rules.json",
                "--generation-config",
                "generation.json",
                "--budget",
                "budget.json",
                "--no-env-file",
                "--output-format",
                format,
            ])
            .args(extra)
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn result(output: &Output, status: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(status),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn server(replacement: &'static str) -> (String, std::thread::JoinHandle<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("test server: {error}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut buffer = [0; 4096];
        let request = loop {
            let count = socket.read(&mut buffer).unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let header = String::from_utf8_lossy(&bytes[..end]);
                let length: usize = header
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|s| s.trim().parse().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= end + 4 + length {
                    break serde_json::from_slice(&bytes[end + 4..end + 4 + length]).unwrap();
                }
            }
        };
        let body = json!({"model": "test-returned", "usage": {"cost": 0.005}, "choices": [{"finish_reason": "stop", "message": {"content": &json!({"replacement": replacement}).to_string()}}]}).to_string();
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        request
    });
    (endpoint, handle)
}

#[test]
fn decision_cache_options_cannot_silently_create_a_proposal_cache() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    for args in [
        &["--plan", "--no-cache"][..],
        &["--plan", "--cache-dir", "other"],
        &["--plan", "--cache-ttl-seconds", "5"],
    ] {
        let output = fixture.run(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(args[1]));
        assert!(!fixture.0.join(".omnicaliber-cache").exists());
    }
}

#[test]
fn generates_review_only_suggestion_and_revalidates_cache_without_writing_source() {
    let (endpoint, server) = server("Café opens at eight, not nine.\n");
    let fixture = Fixture::new(&endpoint);
    let original = fs::read(fixture.0.join("input.md")).unwrap();
    let report = result(&fixture.run(&[]), 0);
    assert_eq!(server.join().unwrap()["model"], "test-model");
    assert_eq!(report["files"][0]["findings"].as_array().unwrap().len(), 1);
    let suggestion = &report["files"][0]["suggestions"][0];
    assert_eq!(suggestion["fix"]["safety"], "display");
    assert_eq!(suggestion["validation"]["status"], "passed");
    assert_eq!(report["accounting"]["reported_usd"], 0.005);
    let cached = result(&fixture.run(&[]), 0);
    assert_eq!(cached["files"][0]["suggestions"][0]["cached"], true);
    assert_eq!(cached["accounting"]["reported_usd"], 0.0);
    assert_eq!(fs::read(fixture.0.join("input.md")).unwrap(), original);
}

#[test]
fn discovery_failure_keeps_suggestions_for_readable_inputs() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    let report = result(&fixture.run(&["--plan", "missing/*.md"]), 2);
    assert!(report["errors"][0].as_str().unwrap().contains("missing"));
    assert_eq!(report["files"][0]["planned"], 1);
}

#[test]
fn planning_and_shared_candidate_cap_preserve_unprocessed_findings() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.write("second.md", "Another—sentence.");
    let report = result(
        &fixture.run(&["second.md", "--plan", "--max-candidates", "1"]),
        0,
    );
    assert_eq!(report["accounting"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(report["files"].as_array().unwrap().len(), 2);
    assert!(
        report["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["findings_without_suggestion"] == 1)
    );
}

#[test]
fn insufficient_budget_and_unknown_model_preserve_findings_without_dispatch() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.budget(0.001);
    let report = result(&fixture.run(&[]), 2);
    assert_eq!(report["files"][0]["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["accounting"]["budget_skipped"], 1);
    let model = result(&fixture.run(&["--model", "unpriced"]), 2);
    assert_ne!(model["errors"].as_array().unwrap().len(), 0);
    assert_eq!(model["files"][0]["findings"].as_array().unwrap().len(), 1);
}

#[test]
fn failed_validation_preserves_candidate_and_source() {
    let (endpoint, server) = server("Café opens at eight.\n\nNot nine.\n");
    let fixture = Fixture::new(&endpoint);
    let report = result(&fixture.run(&[]), 2);
    server.join().unwrap();
    assert_eq!(
        report["files"][0]["suggestions"][0]["validation"]["status"],
        "incomplete"
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("input.md")).unwrap(),
        "Café opens at eight—not nine.\n"
    );
}

#[test]
fn text_output_locates_findings_at_their_source_line() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.json(
        "rules.json",
        &json!({"rules": {"omnicaliber/repeated-sentence": {}}}),
    );
    fixture.write("input.md", "Intro.\n\nThis sentence has enough words to be repeated. This sentence has enough words to be repeated.");
    let text = fixture.run_format(&[], "text");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("input.md:3:") && text.contains("omnicaliber/repeated-sentence"),
        "{text}"
    );
}

#[test]
fn existing_fixes_and_path_overrides_do_not_dispatch() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.json("rules.json", &json!({"rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/repeated-sentence": {}}, "overrides": [{"files": ["input.md"], "rules": {"omnicaliber/no-em-dash": {"enabled": false}}}]}));
    fixture.write("input.md", "This sentence has enough words to be repeated. This sentence has enough words to be repeated.");
    let text = fixture.run_format(&[], "text");
    assert_eq!(text.status.code(), Some(0));
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("unsafe · not applied"));
    assert!(text.contains("- This sentence has enough words to be repeated."));
    let report = result(&fixture.run(&[]), 0);
    assert_eq!(
        report["files"][0]["findings"][0]["rule_id"],
        "omnicaliber/repeated-sentence"
    );
    assert_eq!(report["files"][0]["findings_without_suggestion"], 0);
    assert_eq!(report["accounting"]["entries"], json!([]));
}

#[test]
fn unsupported_check_keeps_local_findings_and_prevents_generation() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.json(
        "rules.json",
        &json!({"rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-decision-model": {}}}),
    );
    let report = result(&fixture.run(&[]), 2);
    assert_eq!(report["files"][0]["findings"].as_array().unwrap().len(), 1);
    assert_ne!(report["files"][0]["errors"].as_array().unwrap().len(), 0);
    assert_eq!(report["accounting"]["entries"], json!([]));
}

#[test]
fn one_budget_covers_generation_across_files() {
    let (endpoint, server) = server("Café opens at eight, not nine.\n");
    let fixture = Fixture::new(&endpoint);
    fixture.budget(0.01);
    fixture.write("second.md", "Another—sentence.");
    let report = result(&fixture.run(&["second.md"]), 2);
    server.join().unwrap();
    assert_eq!(
        report["files"][0]["suggestions"].as_array().unwrap().len(),
        1
    );
    assert_eq!(report["accounting"]["budget_skipped"], 1);
    assert_eq!(report["files"][1]["findings_without_suggestion"], 1);
}

#[test]
fn cache_cannot_overwrite_source_and_fix_flags_are_rejected() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.write("input.md", "");
    let output = fixture.run(&["--cache", "input.md"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read(fixture.0.join("input.md")).unwrap(), b"");
    for flag in ["--fix", "--unsafe-fixes"] {
        assert_eq!(fixture.run(&[flag]).status.code(), Some(2));
    }
}

#[test]
fn cache_hard_link_cannot_modify_source() {
    for alias in [
        "alias.sqlite3",
        "alias.sqlite3-wal",
        "alias.sqlite3-shm",
        "alias.sqlite3-journal",
    ] {
        let fixture = Fixture::new("http://127.0.0.1:1");
        fixture.write("input.md", "");
        fs::hard_link(fixture.0.join("input.md"), fixture.0.join(alias)).unwrap();
        assert_eq!(
            fixture
                .run(&["--plan", "--cache", "alias.sqlite3"])
                .status
                .code(),
            Some(2)
        );
        assert_eq!(fs::read(fixture.0.join("input.md")).unwrap(), b"");
    }
}

#[test]
fn aggregate_findings_retain_supporting_evidence_when_generation_is_refused() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.json(
        "rules.json",
        &json!({"rules": {"omnicaliber/em-dash-frequency": {"options": {"max_per_1000_words": 0}}}}),
    );
    let report = result(&fixture.run(&[]), 2);
    let frequency = &report["files"][0]["findings"][0]["frequency"];
    assert_eq!(frequency["occurrences"].as_array().unwrap().len(), 1);
    assert!(frequency["words"].as_u64().unwrap() > 0);
    assert_eq!(frequency["exceeded"], true);
}

#[test]
fn mdx_suggestions_keep_components_and_javascript() {
    let source = "import { Note } from './note'\n\n<Note>\n  Café opens at <b>eight</b>—not {hour}.\n</Note>\n";
    for (replacement, status) in [
        ("Café opens at <b>eight</b>, not {hour}.", 0),
        ("Café opens at <b>eight</b>, not {fetch('/')}.", 2),
        ("Café opens at <b>eight, not {hour}.", 2),
    ] {
        let (endpoint, server) = server(replacement);
        let fixture = Fixture::new(&endpoint);
        fs::create_dir(fixture.0.join("docs")).unwrap();
        fixture.write("docs/page.mdx", source);
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&fixture.0)
            .env("OPENROUTER_API_KEY", "test-key")
            .args(["suggest", "docs", "--config", "rules.json"])
            .args(["--generation-config", "generation.json"])
            .args(["--budget", "budget.json", "--no-env-file"])
            .args(["--output-format", "json"])
            .output()
            .unwrap();
        let report = result(&output, status);
        let edit = &report["files"][0]["suggestions"][0]["fix"]["edits"][0];
        let start = source.find("Café").unwrap();
        assert_eq!(edit["span"]["start"], start, "{report}");
        server.join().unwrap();
    }
}

#[test]
fn directories_supply_only_files_that_suggestions_support() {
    let fixture = Fixture::new("http://127.0.0.1:1/chat/completions");
    fixture.write("notes.mdx", "Plain text.\n");
    fixture.write("code.rs", "// one — two\n");
    let report = result(&fixture.run(&["--plan", "."]), 0);
    let paths: Vec<_> = report["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["input.md", "notes.mdx"]);
}

#[test]
fn a_directive_without_a_reason_gets_no_request_and_blocks_none() {
    let fixture = Fixture::new("http://127.0.0.1:1");
    fixture.write(
        "input.md",
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nOne\u{2014}two.\n\nThree\u{2014}four.\n",
    );
    let value = result(&fixture.run(&["--plan"]), 0);
    let file = &value["files"][0];
    assert_eq!(file["planned"], 1, "{value}");
    assert_eq!(file["errors"], json!([]), "{value}");
    let findings = file["findings"].as_array().unwrap();
    let rules: Vec<_> = findings.iter().map(|finding| &finding["rule_id"]).collect();
    assert_eq!(rules.len(), 2, "{value}");
    assert!(
        rules.contains(&&json!("omnicaliber/suppression-reason")),
        "{value}"
    );
}

#[test]
fn selected_front_matter_stays_visible_when_only_the_body_can_be_edited() {
    let (endpoint, server) = server("A clear sentence.");
    let fixture = Fixture::new(&endpoint);
    fixture.write("input.md", "---\nTitle: one — two\n---\nA — sentence.\n");
    fixture.json("rules.json", &json!({
        "rules": {"omnicaliber/no-em-dash": {}},
        "overrides": [{"files":["input.md"],"rules":{},"structured":{"front_matter_fields":["Title"]}}]
    }));
    let report = result(&fixture.run(&[]), 2);
    let file = &report["files"][0];
    assert_eq!(file["findings"].as_array().unwrap().len(), 2, "{report}");
    assert!(
        file["errors"][0]
            .as_str()
            .unwrap()
            .contains("editable paragraph")
    );
    assert_eq!(
        file["suggestions"][0]["validation"]["status"], "passed",
        "{report}"
    );
    server.join().unwrap();
}
