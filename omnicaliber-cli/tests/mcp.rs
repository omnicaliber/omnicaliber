//! Exercise fix proposals through the stdio MCP protocol.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

struct Client {
    child: Child,
    output: Receiver<Value>,
    root: PathBuf,
    id: u64,
}

impl Client {
    fn new(name: &str, config: &Value) -> Self {
        Self::launch(name, config, false)
    }

    fn launch(name: &str, config: &Value, budgeted: bool) -> Self {
        Self::launch_with_options(name, config, budgeted, &[])
    }

    fn launch_with_options(name: &str, config: &Value, budgeted: bool, options: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("lint-mcp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
        // Launch elsewhere to exercise --root and path-scoped configuration.
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.args(["mcp", "--root"]).arg(&root);
        if budgeted {
            let budget = root.join("budget.json");
            std::fs::write(
                &budget,
                json!({
                    "source": "test", "budget_usd": 0,
                    "models": {"typesafe/jev-1.14": {
                        "per_request": 1, "input_per_million": 0, "output_per_million": 0,
                        "bytes_per_token": 4, "output_tokens": 0
                    }}
                })
                .to_string(),
            )
            .unwrap();
            std::fs::write(
                root.join("credentials.env"),
                "OPENROUTER_API_KEY=test-no-spend\n",
            )
            .unwrap();
            command
                .args([
                    "--budget",
                    "budget.json",
                    "--env-file",
                    "credentials.env",
                    "--cache-dir",
                    "custom-cache",
                ])
                .env_remove("OPENROUTER_API_KEY");
        }
        command.args(options);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let value = serde_json::from_str(&line.unwrap()).unwrap();
                if sender.send(value).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            output,
            root,
            id: 0,
        };
        let initialized = client.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }),
        );
        assert!(initialized.get("result").is_some(), "{initialized}");
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{value}").unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let value = self.output.recv_timeout(Duration::from_secs(30)).unwrap();
            if value["id"] == self.id {
                return value;
            }
        }
    }

    fn fix(&mut self, arguments: &Value) -> Value {
        let response = self.request(
            "tools/call",
            &json!({"name": "fix", "arguments": arguments}),
        );
        assert_ne!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["structuredContent"].is_object(),
            "{response}"
        );
        response["result"]["structuredContent"].clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.root).ok();
    }
}

const REPEATED: &str =
    "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n";

#[test]
fn fix_proposes_validated_content_without_writing() {
    let mut client = Client::new(
        "proposal",
        &json!({"rules": {"omnicaliber/repeated-sentence": {"severity": "error"}}}),
    );
    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    let tools = client.request("tools/list", &json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 4);
    let fix = tools.iter().find(|tool| tool["name"] == "fix").unwrap();
    assert!(fix["inputSchema"]["properties"]["unsafe_fixes"].is_object());
    assert!(fix["outputSchema"].is_object());

    let safe = client.fix(&json!({"paths": ["a.md"]}));
    assert_eq!(safe["files"][0]["proposal"]["proposed_content"], REPEATED);
    assert_eq!(safe["blocking"], true);
    assert_eq!(safe["incomplete"], false);
    assert_eq!(safe["findings"][0]["rule"], "omnicaliber/repeated-sentence");

    let unsafe_result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    let proposal = &unsafe_result["files"][0]["proposal"];
    assert_eq!(proposal["original_content"], REPEATED);
    assert_eq!(
        proposal["proposed_content"],
        "The quick brown fox jumps over the lazy dog. \n"
    );
    assert_eq!(proposal["passes"], 1);
    assert_eq!(proposal["stop"], "converged");
    assert_eq!(unsafe_result["findings"], json!([]));
    assert_eq!(unsafe_result["errors"], json!([]));
    assert_eq!(unsafe_result["blocking"], false);
    assert_eq!(unsafe_result["incomplete"], false);
    assert!(unsafe_result["budget"].is_null());
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.md")).unwrap(),
        REPEATED
    );
}

#[test]
fn fix_preserves_successes_and_reports_failed_targets() {
    let mut client = Client::new(
        "errors",
        &json!({"rules": {"omnicaliber/repeated-sentence": {}}}),
    );
    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    std::fs::write(client.root.join("bad.md"), [0xff]).unwrap();
    let result = client.fix(&json!({"paths": ["absent.md", "a.md", "bad.md", "a.pdf", "a.docx", "a.png"], "unsafe_fixes": true}));
    assert_eq!(result["files"].as_array().unwrap().len(), 6);
    assert!(result["files"][0]["proposal"].is_null());
    assert_eq!(result["files"][1]["proposal"]["passes"], 1);
    let errors = result["errors"].as_array().unwrap();
    for failed in ["absent.md", "bad.md", "a.pdf", "a.docx", "a.png"] {
        assert!(
            errors
                .iter()
                .any(|error| error.as_str().unwrap().contains(failed)),
            "missing failure for {failed}: {errors:?}"
        );
    }
    assert_eq!(result["incomplete"], true);
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.md")).unwrap(),
        REPEATED
    );

    for paths in [
        json!([]),
        json!(["../a.md"]),
        json!(["/tmp/a.md"]),
        json!(["-"]),
        json!(["a.md", "../a.md"]),
    ] {
        let response = client.request(
            "tools/call",
            &json!({"name": "fix", "arguments": {"paths": paths}}),
        );
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
}

#[test]
fn fix_honors_suppressions_selection_and_configuration_reload() {
    let mut client = Client::new(
        "config",
        &json!({"rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/no-em-dash": {}}}),
    );
    let suppressed = "The quick brown fox jumps over the lazy dog.\n<!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\nThe quick brown fox jumps over the lazy dog.\n";
    std::fs::write(client.root.join("a.md"), suppressed).unwrap();
    let result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    assert_eq!(
        result["files"][0]["proposal"]["proposed_content"],
        suppressed
    );
    assert_eq!(result["findings"], json!([]));

    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    let selected = client.fix(
        &json!({"paths": ["a.md"], "rules": ["omnicaliber/no-em-dash"], "unsafe_fixes": true}),
    );
    assert_eq!(
        selected["files"][0]["proposal"]["proposed_content"],
        REPEATED
    );
    std::fs::write(
        client.root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let reloaded = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    assert_eq!(
        reloaded["files"][0]["proposal"]["proposed_content"],
        REPEATED
    );
    assert_eq!(reloaded["findings"], json!([]));
}

#[test]
fn fix_local_mode_skips_models_and_budgeted_validation_preserves_proposals() {
    let config =
        json!({"rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/unslop-jev": {}}});
    for budgeted in [false, true] {
        let mut client = Client::launch(if budgeted { "paid" } else { "local" }, &config, budgeted);
        std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
        let result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
        assert_eq!(result["files"][0]["proposal"]["passes"], 1);
        assert_eq!(result["incomplete"], budgeted);
        if budgeted {
            assert!(result["budget"]["skipped_requests"].as_u64().unwrap() > 0);
            assert_eq!(result["budget"]["spent_usd"], 0.0);
            assert!(!result["errors"].as_array().unwrap().is_empty());
        } else {
            assert!(result["budget"].is_null());
            assert_eq!(result["errors"], json!([]));
        }
    }
}

#[test]
fn fix_retains_findings_when_deterministic_evaluation_fails() {
    let mut client = Client::new(
        "evaluation",
        &json!({"rules": {
            "omnicaliber/unique-values": {"options": {"unique": {"key": "$.sku"}}}
        }}),
    );
    let source = "{\"sku\":\"a\"}\n{\"sku\":\"a\"}\n{}\n";
    std::fs::write(client.root.join("a.jsonl"), source).unwrap();
    let result = client.fix(&json!({"paths": ["a.jsonl"]}));
    assert!(result["files"][0]["proposal"].is_null(), "{result}");
    assert_eq!(result["incomplete"], true);
    assert_eq!(result["blocking"], true);
    assert_eq!(result["findings"][0]["rule"], "omnicaliber/unique-values");
    assert!(!result["errors"].as_array().unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.jsonl")).unwrap(),
        source
    );
}

#[test]
fn fix_applies_path_overrides_and_keeps_unfixable_findings() {
    let mut client = Client::new(
        "overrides",
        &json!({
            "rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/no-em-dash": {"severity": "error"}},
            "overrides": [{"files": ["skip.md"], "rules": {"omnicaliber/repeated-sentence": {"enabled": false}}}]
        }),
    );
    let text = format!("{REPEATED}one—two\n");
    for path in ["a.md", "skip.md"] {
        std::fs::write(client.root.join(path), &text).unwrap();
    }
    let result = client.fix(&json!({"paths": ["a.md", "skip.md"], "unsafe_fixes": true}));
    assert_eq!(result["files"][0]["proposal"]["passes"], 1);
    assert_eq!(result["files"][1]["proposal"]["proposed_content"], text);
    assert_eq!(result["findings"].as_array().unwrap().len(), 2);
    assert_eq!(result["blocking"], true);
    assert_eq!(result["incomplete"], false);
    let unknown = client.fix(&json!({"paths": ["a.md"], "rules": ["missing-rule"]}));
    assert!(unknown["files"][0]["proposal"].is_null());
    assert_eq!(unknown["incomplete"], true);
}

#[test]
fn budgeted_server_uses_workspace_credentials_and_selected_cache() {
    let client = Client::launch("cache-options", &json!({"rules": {}}), true);
    assert!(client.root.join("custom-cache/decisions.sqlite3").is_file());
    assert!(!client.root.join(".omnicaliber-cache").exists());
}

#[test]
fn cache_bypass_keeps_budgeted_server_storage_free() {
    let client =
        Client::launch_with_options("cache-bypass", &json!({"rules": {}}), true, &["--no-cache"]);
    assert!(!client.root.join("custom-cache").exists());
    assert!(!client.root.join(".omnicaliber-cache").exists());
}

#[test]
fn no_env_file_prevents_budgeted_startup_from_using_workspace_credentials() {
    let client = Client::launch("no-env", &json!({"rules": {}}), true);
    std::fs::write(
        client.root.join(".env"),
        "OPENROUTER_API_KEY=test-no-spend\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["mcp", "--no-env-file", "--root"])
        .arg(&client.root)
        .args(["--budget", "budget.json", "--no-cache"])
        .env_remove("OPENROUTER_API_KEY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPENROUTER_API_KEY"));
}

#[test]
fn lint_reads_workspace_files_and_retains_relative_identity() {
    let mut client = Client::new(
        "lint-root",
        &json!({
            "rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}
        }),
    );
    std::fs::write(client.root.join("draft.md"), "a — b").unwrap();
    let response = client.request(
        "tools/call",
        &json!({
            "name": "lint", "arguments": {"paths": ["draft.md"]}
        }),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], false, "{response}");
    assert!(
        result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["path"] == "draft.md"
                && finding["rule"] == "omnicaliber/no-em-dash"),
        "{response}"
    );
}

#[test]
fn docx_failures_retain_workspace_relative_identity() {
    let mut client = Client::launch(
        "docx-root",
        &json!({"rules": {"omnicaliber/image-visual-jev": {}}}),
        true,
    );
    std::fs::write(client.root.join("broken.docx"), b"invalid archive").unwrap();
    let response = client.request(
        "tools/call",
        &json!({
            "name": "lint", "arguments": {"paths": ["broken.docx"]}
        }),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], true, "{response}");
    assert!(
        result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|error| error.as_str().unwrap().starts_with("broken.docx:")),
        "{response}"
    );
}
